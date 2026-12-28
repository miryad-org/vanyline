/** Images jointes au chat (`images.sdd`) : lecture d'un fichier image en
 *  pièce jointe. Types acceptés : `image/png`, `image/jpeg`, `image/webp` ;
 *  tout autre fichier, une image vide ou trop grande est refusée avec un
 *  message en français nommant le fichier. Le `data` rendu est le base64 NU
 *  (préfixe `data:` retiré) — rien n'est journalisé (Must not). */

/** Image jointe au prochain message (`images.sdd`, Exposes). */
export interface ImageAttachment {
  /** Identifiant unique de la pièce jointe (clé de liste côté composer). */
  id: string;
  /** Type MIME validé de l'image (`image/png`, `image/jpeg`, `image/webp`). */
  mediaType: string;
  /** Contenu en base64, SANS préfixe `data:`. */
  data: string;
  /** Nom du fichier d'origine. */
  name: string;
}

/** Taille maximale d'une image, en octets (4 Mio). */
export const MAX_IMAGE_BYTES = 4 * 1024 * 1024;

/** Somme maximale des images jointes, en octets (23 Mio — le corps de la
 *  route est borné à 32 Mio, base64 compris). */
export const MAX_IMAGES_TOTAL_BYTES = 23 * 1024 * 1024;

/** Types MIME acceptés (`images.sdd`, Must). */
const ACCEPTED_TYPES: ReadonlySet<string> = new Set([
  'image/png',
  'image/jpeg',
  'image/webp',
]);

/** Compteur d'identifiants : unique par lecture, déterministe en test. */
let nextId = 0;

/** Lit `file` en pièce jointe (`images.sdd`, Exposes). Rejette avec un
 *  message en français (nommant le fichier) si le type n'est pas accepté, si
 *  l'image est vide ou si elle dépasse `MAX_IMAGE_BYTES`. La borne du TOTAL
 *  (`MAX_IMAGES_TOTAL_BYTES`) dépend des pièces déjà jointes : elle est
 *  vérifiée par l'appelant (`ChatComposer`), pas ici. */
export function readImage(file: File): Promise<ImageAttachment> {
  if (!ACCEPTED_TYPES.has(file.type)) {
    return Promise.reject(
      new Error(
        `« ${file.name} » : format non pris en charge (PNG, JPEG ou WebP uniquement).`,
      ),
    );
  }
  if (file.size === 0) {
    return Promise.reject(new Error(`« ${file.name} » : image vide.`));
  }
  if (file.size > MAX_IMAGE_BYTES) {
    return Promise.reject(
      new Error(`« ${file.name} » : image trop grande (4 Mio maximum).`),
    );
  }
  return new Promise<ImageAttachment>((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => {
      reject(new Error(`« ${file.name} » : lecture impossible.`));
    };
    reader.onload = () => {
      const result = typeof reader.result === 'string' ? reader.result : '';
      const comma = result.indexOf(',');
      // `result` vaut `data:<mediaType>;base64,<contenu>` : on retire le
      // préfixe jusqu'à la première virgule.
      const data = comma === -1 ? '' : result.slice(comma + 1);
      nextId += 1;
      resolve({
        id: `image-${nextId}`,
        mediaType: file.type,
        data,
        name: file.name,
      });
    };
    reader.readAsDataURL(file);
  });
}