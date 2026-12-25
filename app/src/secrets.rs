//! Résolution des références de secret de l'app — contrat `./secrets.sdd`.

use zeroize::Zeroizing;

use miryad_core::lymaille::LymailleError;
use miryad_core::lymaille::SecretResolver;

/// Préfixe dédié aux références de secret de l'app (`./secrets.sdd` `Exposes`).
pub(crate) const SECRET_PREFIX: &str = "VNL_SECRET_";

/// L'unique résolveur de secrets de l'app (`./secrets.sdd` `Must`) : n'accepte que les
/// références au préfixe [`SECRET_PREFIX`] portant au moins un caractère après, déléguées à
/// `EnvSecretResolver` de miryad-core (comparaison exacte : sensible à la casse, aucun
/// rognage) ; toute autre référence est refusée SANS lire l'environnement. Les références
/// au préfixe `VNL_SECRET_BYOT_` (`SECRET_BYOT_PREFIX` de `./user_secrets.rs`,
/// `./user_secrets.sdd`, décision du 2026-12-25) ne sont JAMAIS résolues par
/// l'environnement — même nom de variable défini ou non, même si la base échoue. Aucune
/// valeur n'est journalisée. `resolve_for` (`./user_secrets.sdd` `Must`) donne d'abord la
/// parole au jeton personnel du `subject`, la variable d'environnement restant le repli
/// (sauf pour une référence BYOT : aucun repli).
#[derive(Debug, Default, Clone)]
pub(crate) struct AppSecretResolver;

#[async_trait::async_trait]
impl SecretResolver for AppSecretResolver {
    fn resolve(&self, reference: &str) -> Result<Zeroizing<String>, LymailleError> {
        // Une référence BYOT (`./user_secrets.sdd`) ne se résout que par le jeton
        // personnel : l'environnement n'est jamais lu pour elle.
        if reference.starts_with(crate::user_secrets::SECRET_BYOT_PREFIX) {
            return Err(LymailleError::SecretUnresolved(reference.to_string()));
        }
        match reference.strip_prefix(SECRET_PREFIX) {
            Some(reste) if !reste.is_empty() => {
                miryad_core::lymaille::EnvSecretResolver.resolve(reference)
            }
            _ => Err(LymailleError::SecretUnresolved(reference.to_string())),
        }
    }

    /// Valeur du jeton personnel de `subject` d'abord, sinon `resolve`
    /// (`./user_secrets.sdd` `Must` : « valeur de l'utilisateur, sinon `resolve(reference)` »).
    /// Seules les références au préfixe [`SECRET_PREFIX`] peuvent être personnelles — même
    /// règle que `resolve`, sans lire la base ni l'environnement pour les autres. Une valeur
    /// indéchiffrable (secret de cookie changé) compte comme absente dans [`UserSecrets::lire`]
    /// (`VNL-APP-USEC-003` journalisé sans la valeur) ; une panne de base
    /// (`VNL-APP-USEC-004` journalisée) retombe sur l'environnement — un tour interactif ne
    /// échoue pas pour une lecture. Aucune valeur ne transite par ces journaux.
    ///
    /// Exception BYOT (`./user_secrets.sdd`, décision du 2026-12-25) : une référence au
    /// préfixe `VNL_SECRET_BYOT_` n'a AUCUN repli environnement — ni si le jeton est
    /// absent, ni si la lecture en base échoue : `SecretUnresolved` dans les deux cas.
    async fn resolve_for(
        &self,
        reference: &str,
        subject: &str,
    ) -> Result<Zeroizing<String>, LymailleError> {
        // Jeton personnel OBLIGATOIRE : jamais la variable d'environnement du même nom,
        // même si la base est en panne (Scenario `jeton propre à chaque utilisateur,
        // sans variable d'environnement`).
        if reference.starts_with(crate::user_secrets::SECRET_BYOT_PREFIX) {
            if let Some(magasin) = crate::user_secrets::magasin() {
                match magasin.lire(subject, reference).await {
                    Ok(Some(valeur)) => return Ok(valeur),
                    // Absente (ou indéchiffrable — journalisée là sans la valeur) :
                    // pas de repli environnement pour une référence BYOT.
                    Ok(None) => {}
                    Err(e) => tracing::warn!(
                        "VNL-APP-USEC-004: lecture du jeton personnel de {subject} pour \
                         {reference} impossible ({e}) ; aucune référence BYOT n'a de repli \
                         environnement"
                    ),
                }
            }
            return Err(LymailleError::SecretUnresolved(reference.to_string()));
        }
        let personnelle = reference
            .strip_prefix(SECRET_PREFIX)
            .filter(|reste| !reste.is_empty())
            .and_then(|_| crate::user_secrets::magasin());
        if let Some(magasin) = personnelle {
            match magasin.lire(subject, reference).await {
                Ok(Some(valeur)) => return Ok(valeur),
                // Absente (ou indéchiffrable — journalisée là sans la valeur) : la
                // variable d'environnement reste le repli.
                Ok(None) => {}
                Err(e) => tracing::warn!(
                    "VNL-APP-USEC-004: lecture du jeton personnel de {subject} pour \
                     {reference} impossible ({e}) ; repli sur la variable d'environnement"
                ),
            }
        }
        self.resolve(reference)
    }
}

#[cfg(test)]
mod tests {
    // Tests des Scenarios de `./secrets.sdd`. Le processus de test ne mute JAMAIS son
    // environnement (`std::env::set_var` est `unsafe` sous l'édition 2024 et le harnais
    // interdit `unsafe_code`) : chaque test se relance lui-même dans un processus fils
    // porteur des variables voulues (`Command::env`, propre au fils) — même pattern que
    // `miryad-core/lymaille/secret.rs` et les tests de `../api/probes.rs`.

    use super::*;
    use std::process::Command;

    /// Marqueur du mode processus fils (la valeur est le Scenario à jouer).
    const MARQUEUR_FILS: &str = "VNL_SECRETS_TEST_MODE";

    /// Relance le test donné dans un processus fils porteur de `mode` et des variables.
    fn relancer(test: &str, mode: &str, vars: &[(&str, &str)]) -> std::process::Output {
        let mut command =
            Command::new(std::env::current_exe().expect("binaire de test introuvable"));
        command
            .arg("--exact")
            .arg(format!("secrets::tests::{test}"))
            .env(MARQUEUR_FILS, mode);
        for (nom, valeur) in vars {
            command.env(nom, valeur);
        }
        command.output().expect("le processus fils se lance")
    }

    /// Le fils a réussi son seul test (sinon : statut et sorties, pour diagnostic).
    fn assert_fils_ok(sortie: &std::process::Output, quoi: &str) {
        let stdout = String::from_utf8_lossy(&sortie.stdout);
        let stderr = String::from_utf8_lossy(&sortie.stderr);
        assert!(
            sortie.status.success() && stdout.contains("test result: ok. 1 passed"),
            "{quoi} : fils en échec, statut {:?}, stdout :\n{stdout}\nstderr :\n{stderr}",
            sortie.status.code(),
        );
    }

    /// Scenario: `référence au préfixe` — `VNL_SECRET_OPENAI` définie, sa valeur est rendue.
    #[test]
    fn reference_au_prefixe_est_resolue() {
        const CLE: &str = "VNL_SECRET_OPENAI";
        const VALEUR: &str = "sk-test-openai";
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                assert_eq!(std::env::var(CLE).expect("prérequis du Scenario"), VALEUR);
                let resolu = AppSecretResolver
                    .resolve(CLE)
                    .expect("une référence au préfixe doit être résolue");
                assert_eq!(&**resolu, VALEUR);
            }
            None => assert_fils_ok(
                &relancer("reference_au_prefixe_est_resolue", "fils", &[(CLE, VALEUR)]),
                "référence au préfixe",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// Scenario: `secrets de l'application refusés` — `COOKIE_SECRET`, `DATABASE_URL`,
    /// `vnl_secret_x`, `VNL_SECRET_` et ` VNL_SECRET_OPENAI` définies : chaque `resolve`
    /// rend `SecretUnresolved` nommant la référence, AUCUN message ne porte une valeur —
    /// et l'environnement n'est pas lu pour elles (une valeur posée ne ressort jamais).
    #[test]
    fn les_secrets_de_application_sont_refuses() {
        const REFUSES: [(&str, &str); 5] = [
            ("COOKIE_SECRET", "valeur-cookie"),
            ("DATABASE_URL", "valeur-base-de-donnees"),
            ("vnl_secret_x", "valeur-minuscule"),
            ("VNL_SECRET_", "valeur-prefixe-seul"),
            (" VNL_SECRET_OPENAI", "valeur-espace"),
        ];
        match std::env::var(MARQUEUR_FILS).ok().as_deref() {
            Some("fils") => {
                for (reference, valeur) in REFUSES {
                    assert_eq!(
                        std::env::var(reference).expect("prérequis du Scenario"),
                        valeur
                    );
                    let erreur = AppSecretResolver
                        .resolve(reference)
                        .expect_err("référence refusée sans le préfixe");
                    match &erreur {
                        LymailleError::SecretUnresolved(portee) => assert_eq!(portee, reference),
                        autre => {
                            panic!("attendu SecretUnresolved({reference:?}), obtenu : {autre:?}")
                        }
                    }
                    let message = erreur.to_string();
                    assert!(
                        message.contains(reference),
                        "la référence doit rester visible dans l'erreur : {message}"
                    );
                    assert!(
                        !message.contains(valeur),
                        "aucun message ne doit porter la valeur : {message}"
                    );
                }
            }
            None => assert_fils_ok(
                &relancer("les_secrets_de_application_sont_refuses", "fils", &REFUSES),
                "secrets de l'application refusés",
            ),
            Some(autre) => panic!("mode fils inattendu : {autre}"),
        }
    }

    /// Scenario: `aucun autre résolveur` — la construction de `EnvSecretResolver` n'apparaît
    /// dans les sources de `app/src` HORS TESTS que dans `secrets.rs` (la délégation du
    /// résolveur). La partie production d'un fichier est celle qui précède son premier
    /// `#[cfg(test)]` (jurisprudence des tests de `../error.rs`) ; les commentaires (dont
    /// doc) sont retirés : seule compte la construction.
    #[test]
    fn aucun_autre_resolveur_construit_env_secret_resolver() {
        let dossier = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for fichier in fichiers_rs(&dossier) {
            let source = std::fs::read_to_string(&fichier)
                .unwrap_or_else(|e| panic!("lecture de {} impossible : {e}", fichier.display()));
            let production = source.split("#[cfg(test)]").next().unwrap_or_default();
            for ligne in production.lines() {
                let code = ligne.split("//").next().unwrap_or(ligne);
                if code.contains("EnvSecretResolver") {
                    assert!(
                        fichier.ends_with("secrets.rs"),
                        "EnvSecretResolver construit hors de secrets.rs : {}",
                        fichier.display()
                    );
                }
            }
        }
    }

    /// Tous les fichiers `.rs` sous `dossier`, récursivement, triés.
    fn fichiers_rs(dossier: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut fichiers = Vec::new();
        let entrees = std::fs::read_dir(dossier)
            .unwrap_or_else(|e| panic!("lecture de {} impossible : {e}", dossier.display()));
        for entree in entrees {
            let chemin = entree.expect("entrée de répertoire lisible").path();
            if chemin.is_dir() {
                fichiers.extend(fichiers_rs(&chemin));
            } else if chemin
                .extension()
                .is_some_and(|extension| extension == "rs")
            {
                fichiers.push(chemin);
            }
        }
        fichiers.sort();
        fichiers
    }
}
