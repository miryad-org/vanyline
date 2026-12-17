//! Préférence personnelle « toolsets par écran » — contrat : `./screen_toolsets.sdd`.
//! Squelette TDD : les hooks sont des stubs à ce stade, les tests portent les Scenario.

use miryad_core::auth::AuthPrincipal;
use miryad_core::resource::{AccessPolicy, HookError, MiryadResource};
use sea_orm::ActiveValue;
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// Type d'écran projet (`dsd/app/sessions.md#DEC-14`) — seul écran dont l'hôte ajoute les
/// toolsets personnels à la résolution du contexte `H_project_…`.
pub(crate) const SCREEN_PROJECT: &str = "project";
/// Type d'écran sandbox (`dsd/app/sessions.md#DEC-14`).
pub(crate) const SCREEN_SANDBOX: &str = "sandbox";
/// Nombre maximal de toolsets nommés par préférence (`VNL-STS-002`).
pub(crate) const MAX_TOOLSETS: usize = 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, utoipa::ToSchema, DeriveEntityModel)]
#[schema(as = ScreenToolsets)]
#[sea_orm(table_name = "vanyline_screen_toolsets")]
pub struct Model {
    #[sea_orm(primary_key)]
    #[serde(default)]
    pub id: i32,
    /// Utilisateur miryad-core propriétaire — posé par miryad-core, jamais éditable.
    #[serde(default)]
    pub owner_id: i32,
    /// Type d'écran : `project` ou `sandbox` (contrôle `VNL-STS-001`).
    pub screen: String,
    /// Tableau de noms de toolsets (contrôle `VNL-STS-002`) — l'existence des toolsets n'est
    /// jamais vérifiée à l'écriture (`Must not`), la lecture filtre.
    pub toolsets: serde_json::Value,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

/// Validation de `screen` : `project` ou `sandbox` — sinon `VNL-STS-001`
/// (`./screen_toolsets.sdd` `Raises`).
fn valider_screen(screen: &str) -> Result<(), HookError> {
    if screen != SCREEN_PROJECT && screen != SCREEN_SANDBOX {
        return Err(HookError::with_code(
            "VNL-STS-001",
            "screen must be one of: project, sandbox",
        ));
    }
    Ok(())
}

/// Validation de la forme du tableau `toolsets` (`VNL-STS-002`) : un tableau de au plus
/// [`MAX_TOOLSETS`] noms, chaînes non vides, sans doublon. L'existence des toolsets n'est
/// JAMAIS vérifiée ici (`Must not`) : un nom peut disparaître ensuite — la lecture filtre
/// (`../../sessions/host.sdd`).
fn valider_forme_toolsets(toolsets: &serde_json::Value) -> Result<(), HookError> {
    let liste = toolsets
        .as_array()
        .ok_or_else(|| HookError::with_code("VNL-STS-002", "toolsets must be an array of names"))?;
    if liste.len() > MAX_TOOLSETS {
        return Err(HookError::with_code(
            "VNL-STS-002",
            format!("toolsets must hold at most {MAX_TOOLSETS} names"),
        ));
    }
    let mut vus: Vec<&str> = Vec::with_capacity(liste.len());
    for nom in liste {
        let nom = nom.as_str().filter(|nom| !nom.is_empty()).ok_or_else(|| {
            HookError::with_code("VNL-STS-002", "toolset names must be non-empty strings")
        })?;
        if vus.contains(&nom) {
            return Err(HookError::with_code(
                "VNL-STS-002",
                "toolsets must not hold duplicates",
            ));
        }
        vus.push(nom);
    }
    Ok(())
}

/// Corps de [`MiryadResource::before_create`] : `screen` et `toolsets` validés. Un champ
/// absent à la création vaut sa forme vide (`""`, JSON null) — refusée par les deux
/// validateurs. Synchrone (aucun accès base) ; le hook rend ce résultat via
/// [`std::future::ready`] (harnais `manual_async_fn`, précédent `../app_settings.rs`).
fn valider_creation(active: ActiveModel) -> Result<ActiveModel, HookError> {
    let screen = match &active.screen {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v.as_str(),
        ActiveValue::NotSet => "",
    };
    valider_screen(screen)?;
    let toolsets = match &active.toolsets {
        ActiveValue::Set(v) | ActiveValue::Unchanged(v) => v,
        ActiveValue::NotSet => &serde_json::Value::Null,
    };
    valider_forme_toolsets(toolsets)?;
    Ok(active)
}

/// Corps de [`MiryadResource::before_update`] : `screen` est immuable (`VNL-STS-003`) ; le
/// `toolsets` porté est revalidé (`VNL-STS-002`) ; `screen` porté à sa valeur courante est
/// accepté (déjà validé à sa pose). Synchrone — même motif que [`valider_creation`].
fn valider_mise_a_jour(active: ActiveModel, existing: &Model) -> Result<ActiveModel, HookError> {
    if let ActiveValue::Set(screen) | ActiveValue::Unchanged(screen) = &active.screen
        && screen != &existing.screen
    {
        return Err(HookError::with_code("VNL-STS-003", "screen is immutable"));
    }
    if let ActiveValue::Set(toolsets) | ActiveValue::Unchanged(toolsets) = &active.toolsets {
        valider_forme_toolsets(toolsets)?;
    }
    Ok(active)
}

impl MiryadResource for Entity {
    fn resource_name() -> &'static str {
        "screen-toolsets"
    }
    fn read_policy() -> AccessPolicy {
        AccessPolicy::OwnerOnly
    }
    fn write_policy() -> AccessPolicy {
        AccessPolicy::OwnerOnly
    }
    fn owner_column() -> Option<Column> {
        Some(Column::OwnerId)
    }

    fn filterable_columns() -> Vec<Column> {
        vec![Column::Screen]
    }

    /// Voir [`valider_creation`].
    fn before_create<C>(
        _db: &C,
        active: Self::ActiveModel,
        _principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        std::future::ready(valider_creation(active))
    }

    /// Voir [`valider_mise_a_jour`].
    fn before_update<C>(
        _db: &C,
        active: Self::ActiveModel,
        existing: &Self::Model,
        _principal: &AuthPrincipal,
    ) -> impl std::future::Future<Output = Result<Self::ActiveModel, HookError>> + Send
    where
        C: sea_orm::ConnectionTrait,
        Self::ActiveModel: Send,
    {
        std::future::ready(valider_mise_a_jour(active, existing))
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {

    use super::*;
    use crate::db::test_support::real_db;
    use sea_orm::{
        ActiveValue::NotSet, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, Set,
    };

    /// Connexion factice pour la forme async des hooks — même motif que `mock_db` des tests
    /// de `../app_settings.rs` : les hooks testés ici n'effectuent aucune requête.
    fn mock_db() -> sea_orm::DatabaseConnection {
        sea_orm::MockDatabase::new(sea_orm::DbBackend::Sqlite).into_connection()
    }

    fn test_principal() -> AuthPrincipal {
        AuthPrincipal {
            subject: "ana".to_string(),
            email: None,
            preferred_username: None,
            source: miryad_core::auth::PrincipalSource::ApiToken { token_id: 1 },
        }
    }

    /// Corps de création (mark-all-set : tout vient du body, comme par `resource_router`).
    fn creation(screen: &str, toolsets: serde_json::Value) -> ActiveModel {
        ActiveModel {
            id: NotSet,
            owner_id: Set(0),
            screen: Set(screen.to_string()),
            toolsets: Set(toolsets),
        }
    }

    /// `Exposes` : contrat de ressource — nom, politiques `OwnerOnly` en lecture ET en
    /// écriture, colonne propriétaire, filtre `screen`.
    #[test]
    fn contrat_de_ressource() {
        assert_eq!(Entity::resource_name(), "screen-toolsets");
        assert_eq!(Entity::read_policy(), AccessPolicy::OwnerOnly);
        assert_eq!(Entity::write_policy(), AccessPolicy::OwnerOnly);
        assert!(matches!(Entity::owner_column(), Some(Column::OwnerId)));
        assert!(
            Entity::filterable_columns()
                .iter()
                .any(|c| matches!(c, Column::Screen)),
            "filtre sur screen attendu"
        );
    }

    /// Scenario: `formes refusées` — `screen = "home"` : `VNL-STS-001`.
    #[tokio::test]
    async fn screen_hors_contrat_refuse() {
        for screen in ["home", "", "Project", "config"] {
            let refus = Entity::before_create(
                &mock_db(),
                creation(screen, serde_json::json!(["a"])),
                &test_principal(),
            )
            .await
            .expect_err("screen hors contrat refusé");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-STS-001"),
                "screen {screen:?} doit porter VNL-STS-001"
            );
        }
    }

    /// Scenario: `formes refusées` — `toolsets = "a"`, `["a", "a"]`, 21 noms : `VNL-STS-002`
    /// trois fois ; les deux écrans contractés et 20 noms passent.
    #[tokio::test]
    async fn toolsets_de_mauvaise_forme_refuses() {
        let forms = [
            serde_json::json!("a"),
            serde_json::json!(["a", "a"]),
            serde_json::json!((0..21).map(|i| format!("t{i}")).collect::<Vec<_>>()),
        ];
        for forme in forms {
            let refus = Entity::before_create(
                &mock_db(),
                creation(SCREEN_PROJECT, forme.clone()),
                &test_principal(),
            )
            .await
            .expect_err("forme refusée attendue");
            assert_eq!(
                refus.code.as_deref(),
                Some("VNL-STS-002"),
                "forme {forme} doit porter VNL-STS-002"
            );
        }
        // Les deux écrans contractés, et 20 noms exactement : acceptés.
        for screen in [SCREEN_PROJECT, SCREEN_SANDBOX] {
            assert!(
                Entity::before_create(
                    &mock_db(),
                    creation(
                        screen,
                        serde_json::json!((0..20).map(|i| format!("t{i}")).collect::<Vec<_>>())
                    ),
                    &test_principal(),
                )
                .await
                .is_ok(),
                "{screen} avec 20 noms doit passer"
            );
        }
    }

    /// `Raises` : `VNL-STS-003` — `screen` modifié par une mise à jour ; un nom non vide
    /// absent et un doublon à la mise à jour portent `VNL-STS-002`.
    #[tokio::test]
    async fn maj_screen_immuable_et_formes_revalidees() {
        let existante = Model {
            id: 1,
            owner_id: 7,
            screen: SCREEN_SANDBOX.to_string(),
            toolsets: serde_json::json!(["a"]),
        };

        let deplacee = ActiveModel {
            screen: Set(SCREEN_PROJECT.to_string()),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&mock_db(), deplacee, &existante, &test_principal())
            .await
            .expect_err("screen modifié refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-STS-003"));

        let doublon = ActiveModel {
            toolsets: Set(serde_json::json!(["a", "a"])),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&mock_db(), doublon, &existante, &test_principal())
            .await
            .expect_err("doublon à la mise à jour refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-STS-002"));

        let vide = ActiveModel {
            toolsets: Set(serde_json::json!([""])),
            ..existante.clone().into_active_model()
        };
        let refus = Entity::before_update(&mock_db(), vide, &existante, &test_principal())
            .await
            .expect_err("nom vide à la mise à jour refusé");
        assert_eq!(refus.code.as_deref(), Some("VNL-STS-002"));

        // `screen` porté à sa valeur courante et `toolsets` valide : accepté.
        let stable = ActiveModel {
            screen: Set(SCREEN_SANDBOX.to_string()),
            toolsets: Set(serde_json::json!(["a", "b"])),
            ..existante.clone().into_active_model()
        };
        assert!(
            Entity::before_update(&mock_db(), stable, &existante, &test_principal())
                .await
                .is_ok(),
            "mise à jour conforme acceptée"
        );
    }

    /// Scenario: `une ligne par écran` (côté base) — une seconde ligne du même utilisateur
    /// pour le même écran est refusée par l'index unique ; le même écran pour un autre
    /// utilisateur, et un autre écran pour le même utilisateur, passent.
    #[tokio::test]
    async fn une_ligne_par_screen_par_proprietaire() {
        let db = real_db().await;
        let ana = miryad_core::users::resolve_user(&db, "ana", None)
            .await
            .expect("compte d'Ana créé");
        let bob = miryad_core::users::resolve_user(&db, "bob", None)
            .await
            .expect("compte de Bob créé");
        let ligne = |owner: i32, screen: &str| {
            Entity::insert(ActiveModel {
                id: NotSet,
                owner_id: Set(owner),
                screen: Set(screen.to_string()),
                toolsets: Set(serde_json::json!(["a"])),
            })
        };

        ligne(ana.id, SCREEN_SANDBOX)
            .exec(&db)
            .await
            .expect("première ligne d'Ana posée");

        let refus = ligne(ana.id, SCREEN_SANDBOX)
            .exec(&db)
            .await
            .expect_err("la seconde ligne d'Ana pour la sandbox doit être refusée");
        assert!(
            refus.to_string().contains("UNIQUE"),
            "le refus doit venir de l'index unique (409 côté REST), got: {refus}"
        );

        ligne(bob.id, SCREEN_SANDBOX)
            .exec(&db)
            .await
            .expect("l'unicité est par propriétaire");
        ligne(ana.id, SCREEN_PROJECT)
            .exec(&db)
            .await
            .expect("l'unicité est par écran");

        // Le filtre `screen` de l'entité se applique réellement.
        let projets = Entity::find()
            .filter(Column::OwnerId.eq(ana.id))
            .filter(Column::Screen.eq(SCREEN_PROJECT))
            .all(&db)
            .await
            .expect("query succeeds");
        assert_eq!(projets.len(), 1, "une seule ligne projet pour Ana");
    }
}
