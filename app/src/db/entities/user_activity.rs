use sea_orm::entity::prelude::*;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseConnection, DbErr, QueryFilter,
};

/// Seuil contracté (`./user_activity.sdd` `Must`) : une écriture par utilisateur et par
/// heure au plus — exprimé en secondes pour rester une simple comparaison (harnais
/// `arithmetic_side_effects`).
const SEUIL_ECRITURE_SECONDS: i64 = 3_600;

/// Dernière activité de chaque utilisateur (`vanyline_user_activity`), pour compter les
/// utilisateurs actifs au-delà des redémarrages (`dsd/workspaces/observability.md#FR-3`).
/// Ni route, ni adresse, ni historique (`Must not`) : uniquement le subject et la date.
/// Schéma : `../../migration/m20261226_000001_create_vanyline_user_activity.sdd`.
// Consommateurs de production à venir : appel depuis l'authentification et métriques
// d'activité (`./user_activity.sdd`, lots ultérieurs) — permis temporaire documenté
// (tooling.sdd).
#[allow(dead_code)]
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "vanyline_user_activity")]
pub struct Model {
    /// Sujet OIDC de l'utilisateur — clé primaire, pas d'`id`.
    #[sea_orm(primary_key)]
    pub subject: String,
    /// Dernier instant vu (UTC), posé par [`touch`].
    pub last_seen_at: DateTimeUtc,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites.
// Consommateurs de production à venir : voir `Model` — permis temporaire documenté
// (tooling.sdd).
#[allow(dead_code)]
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// Insère ou avance la date d'activité de `subject` à `now` — au plus une écriture par
/// utilisateur et par heure : si la ligne existe et que `last_seen_at` date de moins d'une
/// heure, la base n'est pas touchée (`./user_activity.sdd` `Must`).
///
/// # Errors
///
/// [`DbErr`] propagé de la requête (connexion ou schéma en erreur).
// Consommateurs de production à venir : appel depuis l'authentification
// (`./user_activity.sdd`, lot ultérieur) — permis temporaire documenté (tooling.sdd).
#[allow(dead_code)]
pub async fn touch(db: &DatabaseConnection, subject: &str, now: DateTimeUtc) -> Result<(), DbErr> {
    let existante = Entity::find()
        .filter(Column::Subject.eq(subject))
        .one(db)
        .await?;
    let Some(existante) = existante else {
        // Première activité : insertion (la date ne serait sinon jamais écrite).
        Entity::insert(ActiveModel {
            subject: Set(subject.to_string()),
            last_seen_at: Set(now),
        })
        .exec(db)
        .await?;
        return Ok(());
    };
    // `Must` : ne pas écrire si la date enregistrée a moins d'une heure — une écriture
    // par utilisateur et par heure au plus.
    if now
        .signed_duration_since(existante.last_seen_at)
        .num_seconds()
        >= SEUIL_ECRITURE_SECONDS
    {
        ActiveModel {
            subject: Set(subject.to_string()),
            last_seen_at: Set(now),
        }
        .update(db)
        .await?;
    }
    Ok(())
}

/// Compte les lignes dont `last_seen_at` est postérieur ou égal à `instant`
/// (`./user_activity.sdd` `Exposes`) — la base des « utilisateurs actifs » de
/// `dsd/workspaces/observability.md#FR-3`.
///
/// # Errors
///
/// [`DbErr`] propagé de la requête (connexion ou schéma en erreur).
// Consommateurs de production à venir : métriques d'activité (`./user_activity.sdd`,
// lot ultérieur) — permis temporaire documenté (tooling.sdd).
#[allow(dead_code)]
pub async fn active_since(db: &DatabaseConnection, instant: DateTimeUtc) -> Result<u64, DbErr> {
    use sea_orm::PaginatorTrait;
    Entity::find()
        .filter(Column::LastSeenAt.gte(instant))
        .count(db)
        .await
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::db::test_support::real_db;
    use sea_orm::{ActiveValue::Set, ColumnTrait, EntityTrait, QueryFilter};

    /// Horodatage fixe — `chrono::DateTime::from_timestamp` (harnais
    /// `arithmetic_side_effects` : aucune arithmétique entière brute, même en test).
    fn instant(seconde: i64) -> DateTimeUtc {
        chrono::DateTime::from_timestamp(seconde, 0).expect("valid instant")
    }

    /// Pose une ligne (`subject`, `last_seen_at`) directement par l'`ActiveModel` —
    /// seed, pas le comportement testé.
    async fn inserer(db: &DatabaseConnection, subject: &str, vu: DateTimeUtc) {
        Entity::insert(ActiveModel {
            subject: Set(subject.to_string()),
            last_seen_at: Set(vu),
        })
        .exec(db)
        .await
        .expect("row inserts");
    }

    /// Relit la ligne de `subject`.
    async fn ligne(db: &DatabaseConnection, subject: &str) -> Model {
        Entity::find()
            .filter(Column::Subject.eq(subject))
            .one(db)
            .await
            .expect("query succeeds")
            .expect("row exists")
    }

    /// Scenario: `activite_rafraichie_au_plus_une_fois_par_heure` — une ligne vue il y a
    /// 10 minutes (touch : inchangée, moins d'une heure), une autre vue il y a 2 heures
    /// (touch : porte la nouvelle date).
    #[tokio::test]
    async fn activite_rafraichie_au_plus_une_fois_par_heure() {
        let db = real_db().await;
        let now = instant(1_700_000_000);
        inserer(&db, "alice", instant(1_699_999_400)).await; // vue il y a 10 minutes
        inserer(&db, "bob", instant(1_699_992_800)).await; // vue il y a 2 heures

        touch(&db, "alice", now).await.expect("touch alice");
        touch(&db, "bob", now).await.expect("touch bob");

        assert_eq!(
            ligne(&db, "alice").await.last_seen_at,
            instant(1_699_999_400),
            "vue il y a 10 minutes : moins d'une heure, la date ne doit pas être écrite"
        );
        assert_eq!(
            ligne(&db, "bob").await.last_seen_at,
            now,
            "vue il y a 2 heures : la ligne doit porter la nouvelle date"
        );
    }

    /// `Exposes` — `@touch` insère quand la ligne est absente (la date ne serait sinon
    /// jamais écrite). Pas de `Scenario` dédié : dérivé de `Exposes`.
    #[tokio::test]
    async fn touch_insere_quand_absent() {
        let db = real_db().await;
        let now = instant(1_700_000_000);

        touch(&db, "carole", now)
            .await
            .expect("touch insère la ligne");
        assert_eq!(ligne(&db, "carole").await.last_seen_at, now);
    }

    /// `Exposes` — `@active_since(db, instant)` compte les lignes `last_seen_at >=
    /// instant` : la ligne exacte au seuil compte, la ligne antérieure non. Pas de
    /// `Scenario` dédié : dérivé de `Exposes`.
    #[tokio::test]
    async fn active_since_compte_depuis_instant() {
        let db = real_db().await;
        let seuil = instant(1_699_913_600);
        inserer(&db, "alice", seuil).await;
        inserer(&db, "bob", instant(1_699_910_000)).await;

        assert_eq!(
            active_since(&db, seuil).await.expect("count succeeds"),
            1,
            "seule la ligne à ou après le seuil compte"
        );
    }
}
