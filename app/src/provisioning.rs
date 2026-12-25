//! Provisionnement du compte de service `system:provisioning` à partir du
//! jeton fourni par `VNL_PROVISIONING_TOKEN` — contrat : `./provisioning.sdd`.
//!
//! Appelée par `main` au démarrage, APRÈS les migrations et AVANT de servir :
//! variable posée, le compte et son jeton nommés `provisioning` (groupe
//! `admin`, sans expiration) sont garantis idempotents et tout AUTRE jeton de
//! ce sujet est retiré (rotation) ; variable absente, vide ou trop courte,
//! aucun compte n'est créé et les jetons que le sujet aurait encore sont
//! retirés (retirer le Secret coupe l'accès). Le jeton et son empreinte ne
//! sont JAMAIS journalisés.

use miryad_core::auth::AuthError;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};

/// Variable d'environnement lue au démarrage : le jeton de provisionnement.
pub const TOKEN_ENV_VAR: &str = "VNL_PROVISIONING_TOKEN";

/// Sujet du compte de service provisionné (`system:` sépare les comptes
/// machines des `sub` OIDC humains).
pub const SUBJECT: &str = "system:provisioning";

/// Nom du jeton garanti par le provisionnement (rotation : tout autre jeton
/// du sujet est retiré).
pub const TOKEN_NAME: &str = "provisioning";

/// Longueur minimale du jeton fourni — en dessous, ni compte ni jeton, les
/// anciens retirés, `VNL-APP-PROV-001` journalisé, l'app démarre quand même.
pub const MIN_TOKEN_LEN: usize = 32;

/// Point d'entrée appelé par `main` après les migrations : lit
/// [`TOKEN_ENV_VAR`] puis délègue à [`provision`].
pub async fn provision_from_env(db: &DatabaseConnection, pepper: &str) -> Result<(), AuthError> {
    let token = std::env::var(TOKEN_ENV_VAR).ok();
    provision(db, token.as_deref(), pepper).await
}

/// Cœur du provisionnement (contrat `./provisioning.sdd` §Must) :
/// - [`TOKEN_ENV_VAR`] posée et au moins [`MIN_TOKEN_LEN`] caractères :
///   [`miryad_core::users::ensure_service_account`] avec ce sujet, ce jeton,
///   ce poivre, le groupe `admin` et sans expiration, puis retrait de tout
///   AUTRE jeton du sujet (rotation — l'ancien ne vaut plus rien). Rejouable
///   à chaque démarrage, sûr à plusieurs répliques ;
/// - absente ou vide : aucun compte créé, retrait des jetons que le sujet
///   aurait encore (retirer le Secret coupe l'accès) ;
/// - moins de [`MIN_TOKEN_LEN`] caractères : ni compte ni jeton, anciens
///   retirés, `VNL-APP-PROV-001` journalisé SANS la valeur, l'app démarre ;
/// - échec de base : l'erreur remonte — `main` journalise `VNL-APP-PROV-002`
///   et ne démarre pas (comme une migration).
///
/// Les jetons d'un AUTRE sujet ne sont jamais touchés. Le jeton et son
/// empreinte ne sont jamais journalisés.
///
/// # Errors
///
/// [`AuthError`] propagé par [`miryad_core::users::ensure_service_account`]
/// et par le retrait des jetons (panne de base uniquement — les cas « pas de
/// variable » et « jeton trop court » rendent `Ok`).
pub async fn provision(
    db: &DatabaseConnection,
    token: Option<&str>,
    pepper: &str,
) -> Result<(), AuthError> {
    match token {
        // Variable absente ou vide : aucun compte créé ; retirer les jetons
        // que ce sujet aurait encore (retirer le Secret coupe l'accès).
        None | Some("") => retirer_jetons(db, None).await,
        // Jeton de moins de 32 caractères : ni compte ni jeton, les anciens
        // retirés, erreur journalisée SANS la valeur — l'app démarre.
        Some(t) if t.chars().count() < MIN_TOKEN_LEN => {
            tracing::error!(
                "VNL-APP-PROV-001: {TOKEN_ENV_VAR} trop court (< {MIN_TOKEN_LEN} caractères) : \
                 aucun compte ni jeton créé, anciens jetons retirés"
            );
            retirer_jetons(db, None).await
        }
        // Variable posée : compte + jeton nommés garantis idempotents
        // (rejouable à chaque démarrage, sûr à plusieurs répliques), puis
        // rotation — tout AUTRE jeton de ce sujet est retiré (l'ancien ne
        // vaut plus rien). Le jeton courant est la ligne que `validate_token`
        // résout (source `ApiToken`) : `ensure_token` est indexé par
        // empreinte, pas par nom — deux rotations successives laissent deux
        // lignes nommées `provisioning`, seule l'empreinte du jeton fourni
        // doit survivre.
        Some(t) => {
            miryad_core::users::ensure_service_account(
                db,
                SUBJECT,
                t,
                TOKEN_NAME,
                &[miryad_core::users::ADMIN_GROUP_NAME.to_string()],
                None,
                pepper,
            )
            .await?;
            let principal = miryad_core::auth::validate_token(db, t, pepper).await?;
            // Inatteignable : `validate_token` ne résout que des tokens API.
            // Repli sûr : aucun retrait — le jeton garanti par
            // `ensure_service_account` vient d'être validé.
            let courant = if let miryad_core::auth::PrincipalSource::ApiToken { token_id } =
                principal.source
            {
                Some(token_id)
            } else {
                tracing::warn!("provisioning : source de principal inattendue, aucun jeton retiré");
                None
            };
            retirer_jetons(db, courant).await
        }
    }
}

/// Retire les jetons API du sujet [`SUBJECT`] ; `garder` est l'identifiant
/// de la ligne du jeton courant à CONSERVER (rotation : les autres ne valent
/// plus), `None` retire tous les jetons du sujet. Aucun autre sujet n'est
/// filtré ni touché.
async fn retirer_jetons(db: &DatabaseConnection, garder: Option<i32>) -> Result<(), AuthError> {
    use miryad_core::auth::token::{Column as TokenColumn, Entity as TokenEntity};
    let mut suppression = TokenEntity::delete_many().filter(TokenColumn::Subject.eq(SUBJECT));
    if let Some(id) = garder {
        suppression = suppression.filter(TokenColumn::Id.ne(id));
    }
    let resultat = suppression.exec(db).await?;
    if resultat.rows_affected > 0 {
        tracing::info!(
            count = resultat.rows_affected,
            "jetons de provisioning retirés"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEPPER: &str = "poivre-de-test-du-provisionnement";
    const JETON_A: &str = "premier-jeton-de-rotation-0123456789abcdef";
    const JETON_B: &str = "second-jeton-de-rotation-0123456789abcdef";

    /// Scenario: instance neuve — variable posée sur une base vide, l'app
    /// démarre puis `POST /api/v1/lymaille_providers` est appelé avec
    /// `Authorization: Bearer <jeton>` : le fournisseur est créé (le jeton
    /// vaut et le compte est `admin` — le montage REST est celui de la
    /// production, `resource_router`).
    #[tokio::test]
    async fn instance_neuve() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt;

        let db = crate::db::test_support::real_db().await;
        // État d'auth construit d'abord : le provisionnement utilise SON
        // poivre (`token_pepper`), comme `main` au démarrage — le router
        // valide le Bearer avec le même.
        let state = crate::auth::test_support::test_auth_state_with_db(db.clone());
        provision(&db, Some(JETON_A), &state.token_pepper)
            .await
            .expect("provisioning sur base vide");

        // Le jeton vaut et désigne le compte de service.
        let principal = miryad_core::auth::validate_token(&db, JETON_A, &state.token_pepper)
            .await
            .expect("jeton de provisioning valide");
        assert_eq!(principal.subject, SUBJECT);

        // `POST /api/v1/lymaille_providers` avec le jeton : créé (l'écriture
        // est réservée aux admins — le compte porte le groupe `admin`).
        let app = axum::Router::new()
            .merge(miryad_core::rest::resource_router::<
                miryad_core::lymaille::definitions::provider::Entity,
                _,
            >())
            .with_state(state);
        let reponse = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/lymaille_providers")
                    .header("Authorization", format!("Bearer {JETON_A}"))
                    .header("Content-Type", "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "provider": {
                                "name": "fournisseur-provisionne",
                                "kind": "openai",
                                "address": "vllm-interne",
                                "auth": null,
                                "level": "user",
                            }
                        })
                        .to_string(),
                    ))
                    .expect("requête valide"),
            )
            .await
            .expect("le routeur ne échoue pas");
        assert!(
            reponse.status().is_success(),
            "le fournisseur est créé avec le jeton de provisioning : {}",
            reponse.status()
        );
    }

    /// Scenario: rotation et retrait — démarrage avec un jeton A, puis un
    /// avec un jeton B, puis un sans variable ; après le deuxième seul B
    /// vaut, après le troisième aucun ; les jetons des autres comptes sont
    /// intacts.
    #[tokio::test]
    async fn rotation_et_retrait() {
        let db = crate::db::test_support::real_db().await;
        // Jeton d'un AUTRE compte — doit rester intact pendant tout le test.
        let autre = miryad_core::auth::issue_token(&db, "sub-autre", "autre", None, PEPPER)
            .await
            .expect("jeton d'un autre compte émis")
            .token;

        // Démarrage avec le jeton A : A vaut.
        provision(&db, Some(JETON_A), PEPPER)
            .await
            .expect("provisioning A");
        assert!(
            miryad_core::auth::validate_token(&db, JETON_A, PEPPER)
                .await
                .is_ok(),
            "après le premier démarrage, A vaut"
        );

        // Démarrage avec le jeton B : seul B vaut (rotation — l'ancien ne
        // vaut plus rien).
        provision(&db, Some(JETON_B), PEPPER)
            .await
            .expect("provisioning B");
        assert!(
            miryad_core::auth::validate_token(&db, JETON_A, PEPPER)
                .await
                .is_err(),
            "après rotation, A ne vaut plus"
        );
        assert!(
            miryad_core::auth::validate_token(&db, JETON_B, PEPPER)
                .await
                .is_ok(),
            "après rotation, B vaut"
        );

        // Démarrage sans variable : aucun jeton du sujet ne vaut.
        provision(&db, None, PEPPER)
            .await
            .expect("retrait sans variable");
        assert!(
            miryad_core::auth::validate_token(&db, JETON_B, PEPPER)
                .await
                .is_err(),
            "après retrait, aucun jeton du sujet ne vaut"
        );

        // Les jetons des autres comptes sont intacts.
        assert!(
            miryad_core::auth::validate_token(&db, &autre, PEPPER)
                .await
                .is_ok(),
            "les jetons des autres comptes sont intacts"
        );
    }

    /// Scenario: sans variable — base neuve sans la variable, l'app démarre :
    /// aucun compte `system:provisioning` n'existe.
    #[tokio::test]
    async fn sans_variable() {
        let db = crate::db::test_support::real_db().await;
        provision(&db, None, PEPPER)
            .await
            .expect("variable absente : pas d'erreur, l'app démarre");

        let compte = miryad_core::users::user::Entity::find()
            .filter(miryad_core::users::user::Column::Subject.eq(SUBJECT))
            .one(&db)
            .await
            .expect("relecture réussit");
        assert!(
            compte.is_none(),
            "aucun compte system:provisioning n'existe sans variable"
        );
    }

    /// Writer de capture pour le journal du test (même patron que
    /// `migration::tests::CaptureJournal`).
    #[derive(Clone)]
    struct CaptureJournal(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for CaptureJournal {
        fn write(&mut self, octets: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend_from_slice(octets);
            Ok(octets.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl tracing_subscriber::fmt::MakeWriter<'_> for CaptureJournal {
        type Writer = CaptureJournal;

        fn make_writer(&self) -> Self::Writer {
            CaptureJournal(std::sync::Arc::clone(&self.0))
        }
    }

    /// Scenario: jeton trop court — `VNL_PROVISIONING_TOKEN=secret` : l'app
    /// démarre (pas d'erreur), aucun jeton ne vaut, et `VNL-APP-PROV-001` est
    /// journalisé SANS la valeur (ni le jeton ni son empreinte).
    #[test]
    fn jeton_trop_court() {
        use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt as _;

        // Runtime dédié, test synchrone : l'appel est entouré du subscriber
        // de capture par `with_default` (closure synchrone) — même motif que
        // `migration::tests::retour_arriere_sans_effet`.
        let runtime = tokio::runtime::Runtime::new().expect("runtime de test créé");
        let db = runtime.block_on(crate::db::test_support::real_db());

        let journal = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(CaptureJournal(std::sync::Arc::clone(&journal))),
        );
        let rendu = tracing::subscriber::with_default(subscriber, || {
            runtime.block_on(provision(&db, Some("secret"), PEPPER))
        });
        rendu.expect("jeton trop court : l'app démarre quand même (Ok)");

        let texte = String::from_utf8(
            journal
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        )
        .expect("journal en UTF-8");
        assert!(
            texte.contains("VNL-APP-PROV-001"),
            "VNL-APP-PROV-001 est journalisé, journal : {texte}"
        );
        assert!(
            !texte.contains("secret"),
            "la valeur du jeton ne doit jamais être journalisée, journal : {texte}"
        );

        runtime.block_on(async {
            // Ni compte ni jeton.
            let compte = miryad_core::users::user::Entity::find()
                .filter(miryad_core::users::user::Column::Subject.eq(SUBJECT))
                .one(&db)
                .await
                .expect("relecture réussit");
            assert!(
                compte.is_none(),
                "aucun compte créé avec un jeton trop court"
            );
            assert!(
                miryad_core::auth::validate_token(&db, "secret", PEPPER)
                    .await
                    .is_err(),
                "aucun jeton ne vaut"
            );
        });
    }
}
