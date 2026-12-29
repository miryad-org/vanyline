//! Sources de veille d'un projet (`vanyline_project_feeds`) — contrat : `./entity.sdd`.
//!
//! La table ne porte que la DÉCLARATION d'une source : une ligne par (Owner, projet, URL),
//! scopée par Owner comme les artefacts (`dsd/app/feeds.md#DEC-2`). L'abonnement du flux et
//! ses entrées appartiennent à la crate de miryad-core (feature `feeds`) ; aucune clé
//! étrangère vers ses tables (`Must` de `./entity.sdd` — la dérive est corrigée par le
//! réconciliateur, `./sources.sdd`).

// Aucun consommateur de production avant les lots 19 (`./sources.sdd`) et 20
// (`../api/feeds.sdd`) — exemption `dead_code` du fichier entier, justification d'une
// ligne citant la spec (`./entity.sdd`, harnais `tooling.sdd`).
#![allow(dead_code)]

use crate::error::AppError;
use sea_orm::entity::prelude::*;

/// Déclaration d'une source de veille d'un projet (`dsd/app/feeds.md#FR-1`, `P-2`,
/// `DEC-2`) : URL du flux, libellé court et type libre (`issues`, `releases`, `autre`).
/// Le contenu des entrées n'est JAMAIS stocké ici (`Must not`).
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "vanyline_project_feeds")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    /// Utilisateur propriétaire de la source — cloisonnement par Owner, sans clé
    /// étrangère (`Must` de `./entity.sdd`).
    pub owner_id: i32,
    /// Nom du projet déclarant la source (unicité avec `owner_id` et `url`).
    pub project_name: String,
    /// URL du flux — 1 à 2048 octets, schéma `http`/`https`, sans identifiants
    /// (`VNL-APP-FDS-010`).
    pub url: String,
    /// Libellé court — 1 à 80 caractères (`VNL-APP-FDS-010`).
    pub label: String,
    /// Type libre — `issues`, `releases` ou `autre` (`VNL-APP-FDS-010`).
    pub kind: String,
    /// Identifiant du flux de la crate de miryad-core (abonnement de l'Owner).
    pub feed_id: i32,
    /// Horodatage de création, posé par défaut de la table.
    pub created_at: DateTimeUtc,
}

/// Aucune relation `SeaORM` déclarée : les accès sont des filtres explicites.
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// Marqueur du refus de validation avant écriture (`./entity.sdd` `Must`) — porté par
/// l'erreur, pas de variante dédiée tant que `../error.sdd` n'est pas amendée (motif
/// `VNL-APP-NTF-*` de `../notifications.rs`).
const CODE_VALIDATION: &str = "VNL-APP-FDS-010";
/// Borne haute de `url` en octets (`./entity.sdd` `Must`).
const MAX_URL_OCTETS: usize = 2048;
/// Borne haute de `label` en caractères (`./entity.sdd` `Must`).
const MAX_LABEL_CARACTERES: usize = 80;
/// Les trois `kind` contractés (`./entity.sdd` `Must`).
const KINDS: [&str; 3] = ["issues", "releases", "autre"];

/// Refus de validation : [`AppError`] portant `VNL-APP-FDS-010` suivi d'une cause fixe
/// nommant la règle violée. Jamais l'URL complète — elle peut porter une requête
/// (`./entity.sdd` `Must`), et des identifiants ne sortent jamais d'ici (`Must not`).
fn rejet(cause: &str) -> AppError {
    AppError::InternalError(format!("{CODE_VALIDATION}: {cause}"))
}

/// Validation d'une source AVANT toute écriture (`./entity.sdd` `Must`) : `url` de 1 à
/// [`MAX_URL_OCTETS`] octets, schéma `http` ou `https` seulement, sans identifiants ;
/// `label` de 1 à [`MAX_LABEL_CARACTERES`] caractères ; `kind` parmi [`KINDS`]. Fonction
/// pure — aucune écriture n'est possible depuis elle (« rien n'est écrit »).
///
/// # Errors
///
/// [`AppError`] portant `VNL-APP-FDS-010` — message SANS l'URL complète quand elle porte
/// une requête (aucune URL, ni aucun identifiant, dans un message de refus).
pub(crate) fn valider(url: &str, label: &str, kind: &str) -> Result<(), AppError> {
    valider_url(url)?;
    if label.is_empty() {
        return Err(rejet("label must not be empty"));
    }
    if label.chars().count() > MAX_LABEL_CARACTERES {
        return Err(rejet("label must be at most 80 characters"));
    }
    if !KINDS.contains(&kind) {
        return Err(rejet("kind must be one of: issues, releases, autre"));
    }
    Ok(())
}

/// `url` : non vide, au plus [`MAX_URL_OCTETS`] octets, schéma `http` ou `https`
/// (casse indifférente), sans identifiants dans l'autorité.
fn valider_url(url: &str) -> Result<(), AppError> {
    if url.is_empty() {
        return Err(rejet("url must not be empty"));
    }
    if url.len() > MAX_URL_OCTETS {
        return Err(rejet("url must be at most 2048 bytes"));
    }
    let (scheme, reste) = url
        .split_once("://")
        .ok_or_else(|| rejet("url scheme must be http or https"))?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err(rejet("url scheme must be http or https"));
    }
    // L'autorité s'arrête au premier `/`, `?` ou `#` : un `@` plus loin (chemin, requête,
    // fragment) n'est pas un identifiant.
    let autorite = reste.split(['/', '?', '#']).next().unwrap_or_default();
    if autorite.contains('@') {
        return Err(rejet("url must not carry credentials"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::valider;
    use crate::db::test_support::real_db;
    use crate::error::AppError;
    use sea_orm::{ActiveValue::NotSet, ConnectionTrait, EntityTrait, Statement, Value};

    /// Marqueur du refus de validation (`./entity.sdd` `Must`).
    const MARQUEUR: &str = "VNL-APP-FDS-010";

    /// La table des sources — nom porté par la migration et l'entité.
    const TABLE: &str = "vanyline_project_feeds";

    /// Une erreur porte-t-elle le marqueur du contrat ?
    fn porte_le_marqueur(erreur: &AppError) -> bool {
        erreur.to_string().contains(MARQUEUR)
    }

    /// Nombre de lignes d'une table (`sqlite_master` / `COUNT(*)`).
    async fn scalar_i64(db: &sea_orm::DatabaseConnection, sql: &str) -> i64 {
        let stmt = Statement::from_sql_and_values(db.get_database_backend(), sql, []);
        db.query_one_raw(stmt)
            .await
            .expect("scalar query runs")
            .expect("scalar query returns a row")
            .try_get_by_index::<i64>(0)
            .expect("scalar decodes as integer")
    }

    /// La table existe-t-elle ? (`sqlite_master`.)
    async fn table_existe(db: &sea_orm::DatabaseConnection, table: &str) -> bool {
        let stmt = Statement::from_sql_and_values(
            db.get_database_backend(),
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?",
            [Value::from(table.to_string())],
        );
        db.query_one_raw(stmt)
            .await
            .expect("sqlite_master is queryable")
            .expect("COUNT returns a row")
            .try_get_by_index::<i64>(0)
            .expect("count decodes")
            == 1
    }

    /// `Must` — les formes contractées passent : URL `http`/`https` (schéma insensible à la
    /// casse), avec requête, avec port, de 2048 octets exactement, `@` dans le chemin (pas
    /// un identifiant) ; libellé de 1 à 80 caractères ; les trois `kind`.
    #[test]
    fn valider_formes_contractees_acceptees() {
        let url_2048 = format!("https://example.org/{}", "x".repeat(2048 - 20));
        assert_eq!(url_2048.len(), 2048, "la borne est atteinte exactement");
        let cas_conformes = [
            ("http://example.org/atom", "flux", "issues"),
            ("https://example.org/atom", "flux", "releases"),
            ("HTTPS://example.org/Atom", "FLUX", "autre"),
            ("https://example.org/atom?page=2", "flux", "issues"),
            ("https://example.org:8080/atom", "flux", "releases"),
            ("https://example.org/a@b", "flux", "autre"),
            (url_2048.as_str(), "flux", "issues"),
            ("https://example.org/atom", "x", "issues"),
            ("https://example.org/atom", &"y".repeat(80), "releases"),
        ];
        for (url, label, kind) in cas_conformes {
            assert!(
                valider(url, label, kind).is_ok(),
                "conforme attendu : url={url:?} label.len()={} kind={kind}",
                label.chars().count()
            );
        }
    }

    /// `Must` — hors bornes : URL vide, URL de 2049 octets, libellé de 81 caractères :
    /// chacune rend `VNL-APP-FDS-010`.
    #[test]
    fn valider_hors_bornes_refuse() {
        let url_2049 = format!("https://example.org/{}", "x".repeat(2049 - 20));
        assert_eq!(url_2049.len(), 2049, "la borne est dépassée d'un octet");
        let refus = [
            ("", "flux", "issues"),
            (url_2049.as_str(), "flux", "issues"),
            ("https://example.org/atom", &"y".repeat(81), "issues"),
        ];
        for (url, label, kind) in refus {
            let erreur =
                valider(url, label, kind).expect_err(&format!("hors bornes refusé : kind={kind}"));
            assert!(
                porte_le_marqueur(&erreur),
                "doit porter {MARQUEUR}, obtenu : {erreur}"
            );
        }
    }

    /// Scenario: `bornes` — une URL `ftp://x`, une URL avec identifiants, un libellé vide,
    /// un `kind` inconnu : chacune rend `VNL-APP-FDS-010`, rien n'est écrit.
    #[tokio::test]
    async fn bornes() {
        let refus = [
            ("ftp://x", "flux", "issues"),
            ("https://user:pass@example.org/atom", "flux", "issues"),
            ("https://example.org/atom", "", "issues"),
            ("https://example.org/atom", "flux", "bugs"),
        ];
        for (url, label, kind) in refus {
            let erreur =
                valider(url, label, kind).expect_err(&format!("refus attendu : kind={kind}"));
            assert!(
                porte_le_marqueur(&erreur),
                "doit porter {MARQUEUR}, obtenu : {erreur}"
            );
        }
        // « rien n'est écrit » : `valider` est pure (aucune écriture possible depuis elle)
        // et, côté base, la table des sources est vide après les tentatives ci-dessus.
        let db = real_db().await;
        assert!(
            table_existe(&db, TABLE).await,
            "témoin positif : la table doit exister après la chaîne de migrations"
        );
        assert_eq!(
            scalar_i64(&db, &format!("SELECT COUNT(*) FROM {TABLE}")).await,
            0,
            "aucune ligne ne doit avoir été écrite"
        );
    }

    /// `Must` — un message de refus ne porte jamais l'URL complète quand elle porte une
    /// requête, ni des identifiants : message fixe nommant la règle violée.
    #[test]
    fn message_de_refus_sans_url_complete_ni_identifiants() {
        let avec_requete = valider("https://example.org/atom?jeton=SECRET", "", "issues")
            .expect_err("libellé vide refusé");
        let message = avec_requete.to_string();
        assert!(
            porte_le_marqueur(&avec_requete),
            "marqueur attendu : {message}"
        );
        assert!(
            !message.contains("SECRET") && !message.contains("example.org"),
            "le message ne doit pas porter l'URL complète (requête) : {message}"
        );

        let avec_identifiants = valider("https://user:pass@example.org/atom", "flux", "issues")
            .expect_err("identifiants refusés");
        let message = avec_identifiants.to_string();
        assert!(
            porte_le_marqueur(&avec_identifiants),
            "marqueur attendu : {message}"
        );
        assert!(
            !message.contains("pass") && !message.contains("user"),
            "le message ne doit jamais porter des identifiants : {message}"
        );
    }

    /// Scenario: `unicité` — une source (Owner A, projet `p`, URL `u`) insérée deux fois :
    /// la deuxième est refusée ; la même URL pour (Owner B, `p`, `u`) réussit.
    #[tokio::test]
    async fn unicite() {
        use crate::feeds::entity::{ActiveModel, Entity};
        use sea_orm::Set;

        let db = real_db().await;
        assert!(
            table_existe(&db, TABLE).await,
            "témoin positif : la table doit exister"
        );
        let ligne = |owner: i32| ActiveModel {
            id: NotSet,
            owner_id: Set(owner),
            project_name: Set("p".to_string()),
            url: Set("https://example.org/atom".to_string()),
            label: Set("flux".to_string()),
            kind: Set("issues".to_string()),
            feed_id: Set(1),
            created_at: NotSet,
        };
        Entity::insert(ligne(1))
            .exec(&db)
            .await
            .expect("première insertion (Owner A)");

        let doublon = Entity::insert(ligne(1)).exec(&db).await;
        let erreur = doublon.expect_err("la même source doit être refusée");
        assert!(
            erreur.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique, obtenu : {erreur}"
        );

        Entity::insert(ligne(2))
            .exec(&db)
            .await
            .expect("un autre Owner avec la même URL réussit");
        assert_eq!(
            scalar_i64(&db, &format!("SELECT COUNT(*) FROM {TABLE}")).await,
            2,
            "deux lignes : une par Owner"
        );
    }

    /// Scenario: `migration réversible` (`./entity.sdd`) — sur une base migrée dont la
    /// chaîne se termine par les flux, la migration de données
    /// `m20261222_000001_migrate_schedules_to_triggers` (dont le `down` est un no-op), les
    /// jetons personnels `m20261224_000001`, l'activité utilisateur `m20261226_000001`, les
    /// choix d'agents `m20261227_000001`, les contextes projet `m20261228_000001`, les
    /// sous-agents `m20261228_000002` puis le format des artefacts
    /// `m20261229_000001_add_artifacts_format` : `down` de HUIT pas (format des artefacts,
    /// sous-agents, contextes projet, choix d'agents, activité, jetons, planification, flux)
    /// puis `up` : la table `vanyline_project_feeds` existe, disparaît, puis revient.
    /// (2026-12-26 : « trois »→« quatre » pas — `m20261226_000001_create_vanyline_user_
    /// activity` ajoutée en fin de chaîne ; `./entity.sdd` doit être alignée par spec-dd.
    /// 2026-12-27 : « quatre »→« cinq » pas — `m20261227_000001_create_vanyline_agent_
    /// choices` ajoutée en fin de chaîne ; `./entity.sdd` doit être alignée par spec-dd.
    /// 2026-12-28 : « cinq »→« six » pas — `m20261228_000002_create_vanyline_project_
    /// subagents` ajoutée en fin de chaîne ; `./entity.sdd` doit être alignée par spec-dd.
    /// 2026-12-28 : « six »→« sept » pas — `m20261228_000001_create_vanyline_project_
    /// contexts` insérée AVANT `m20261228_000002` (ordre des timestamps, cf. ./mod.rs) ;
    /// `./entity.sdd` doit être alignée par spec-dd. 2026-12-29 : « sept »→« huit » pas —
    /// `m20261229_000001_add_artifacts_format` ajoutée en fin de chaîne ; `./entity.sdd`
    /// doit être alignée par spec-dd.)
    #[tokio::test]
    async fn migration_reversible() {
        use sea_orm_migration::MigratorTrait;

        let db = real_db().await;
        assert!(
            table_existe(&db, TABLE).await,
            "témoin positif : la table existe après up"
        );

        crate::migration::Migrator::down(&db, Some(9)).await.expect(
            "neuf pas de down : les groupes de projets, le format des artefacts, les sous-agents, les contextes projet, les choix d'agents, l'activité, les jetons, la planification (no-op), puis les flux",
        );
        assert!(
            !table_existe(&db, TABLE).await,
            "la table doit disparaître après down"
        );

        crate::migration::Migrator::up(&db, None)
            .await
            .expect("up complet après le down");
        assert!(
            table_existe(&db, TABLE).await,
            "la table doit revenir après up"
        );
    }

    /// `Must` — aucune clé étrangère vers les tables de la crate (ni `miryad_users`, ni les
    /// tables `miryad_feeds_*`) : la table ne porte que la déclaration.
    #[tokio::test]
    async fn aucune_cle_etrangere() {
        let db = real_db().await;
        assert!(
            table_existe(&db, TABLE).await,
            "témoin positif : la table doit exister"
        );
        let etrangeres = scalar_i64(
            &db,
            &format!("SELECT COUNT(*) FROM pragma_foreign_key_list('{TABLE}')"),
        )
        .await;
        assert_eq!(
            etrangeres, 0,
            "aucune clé étrangère ne doit être posée, obtenu : {etrangeres}"
        );
    }
}
