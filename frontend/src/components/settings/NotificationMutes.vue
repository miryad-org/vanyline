<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { createApiClient } from '../../api/client';
import {
  createNotificationsClient,
  type NotificationKind,
  type NotificationMute,
} from '../../api/notificationsClient';

// Contrat : ../shell/notifications.sdd (« NotificationMutes »). Section « Notifications »
// de l'écran Compte : types notifiables (`listKinds`) avec un interrupteur « Recevoir »,
// coupures par projet listées avec « Rétablir » (`listMutes`, `addMute`, `removeMute`).
// Texte brut partout ; jetons de `theme.css` seulement (`Must` de la spec).

const client = createNotificationsClient(createApiClient());

const kinds = ref<NotificationKind[]>([]);
const mutes = ref<NotificationMute[]>([]);

/** Coupures portant une portée (un projet) : listées à part, avec « Rétablir ». */
const scopedMutes = computed(() => mutes.value.filter((mute) => mute.scope !== null));

/** Le type est reçu tant qu'aucune coupure GLOBALE (`scope: null`, toutes les portées)
 *  ne le porte. Une coupure par projet ne vaut que pour ce projet : l'interrupteur du
 *  type reste « Recevoir » et la coupure est listée à part. */
function receives(kind: string): boolean {
  return !mutes.value.some((mute) => mute.kind === kind && mute.scope === null);
}

/** Recharge types et coupures depuis le serveur (seule source de vérité). Un échec ne
 *  remonte aucune erreur : la section reste vide, ton des surfaces de notifications. */
async function reload(): Promise<void> {
  try {
    const [liste, coupures] = await Promise.all([client.listKinds(), client.listMutes()]);
    kinds.value = liste;
    mutes.value = coupures;
  } catch {
    // Échec silencieux : rien à l'écran.
  }
}

/** Interrupteur « Recevoir » : coupé → `addMute({ kind })` (toutes les portées) ;
 *  rétabli → `removeMute(id)` de la coupure globale du type. L'état rendu suit ensuite
 *  le serveur (`reload`). */
async function toggle(kind: string, event: Event): Promise<void> {
  const checked = (event.target as HTMLInputElement).checked;
  try {
    if (checked) {
      const mute = mutes.value.find((candidate) => candidate.kind === kind && candidate.scope === null);
      if (mute !== undefined) await client.removeMute(mute.id);
    } else {
      await client.addMute({ kind });
    }
  } catch {
    // Silencieux : le rechargement ci-dessous rend l'état réel du serveur.
  }
  await reload();
}

/** « Rétablir » : lève une coupure par projet. */
async function restore(mute: NotificationMute): Promise<void> {
  try {
    await client.removeMute(mute.id);
  } catch {
    // Silencieux : le rechargement ci-dessous rend l'état réel du serveur.
  }
  await reload();
}

onMounted(() => {
  void reload();
});
</script>

<template>
  <section class="notif-mutes" aria-label="Notifications">
    <h2 class="notif-mutes__title">Notifications</h2>

    <div class="notif-mutes__kinds">
      <div v-for="kind in kinds" :key="kind.name" class="notif-mute-kind">
        <div class="notif-mute-kind__text">
          <span class="notif-mute-kind__name">{{ kind.name }}</span>
          <span class="notif-mute-kind__desc">{{ kind.description }}</span>
        </div>
        <label class="notif-switch">
          <input
            type="checkbox"
            :checked="receives(kind.name)"
            @change="toggle(kind.name, $event)"
          />
          <span>Recevoir</span>
        </label>
      </div>
    </div>

    <div v-if="scopedMutes.length > 0" class="notif-mutes__scoped">
      <div v-for="mute in scopedMutes" :key="mute.id" class="notif-mute-scoped">
        <span class="notif-mute-scoped__text">{{ mute.kind }} — projet {{ mute.scope }}</span>
        <button type="button" class="notif-mute-restore" @click="restore(mute)">Rétablir</button>
      </div>
    </div>
  </section>
</template>

<style scoped>
/* Jetons de theme.css seulement (`notifications.sdd`, `Must`) : aucune couleur en dur. */
.notif-mutes {
  display: grid;
  gap: 12px;
  max-width: 760px;
  padding: 20px 24px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  color: var(--text);
}
.notif-mutes__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}
.notif-mutes__kinds {
  display: grid;
  gap: 8px;
}
.notif-mute-kind {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
  padding: 8px 12px;
  background: var(--surface-2);
  border: 1px solid var(--border);
  border-radius: 8px;
}
.notif-mute-kind__text {
  flex: 1;
  min-width: 0;
  display: grid;
  gap: 2px;
}
.notif-mute-kind__name {
  overflow-wrap: anywhere;
  font-size: 13px;
  font-weight: 600;
}
.notif-mute-kind__desc {
  overflow-wrap: anywhere;
  color: var(--muted);
  font-size: 12px;
}
.notif-switch {
  flex: none;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: var(--ctl-h);
  color: var(--muted);
  font-size: 13px;
  cursor: pointer;
}
.notif-switch input {
  accent-color: var(--accent);
}
.notif-mutes__scoped {
  display: grid;
  gap: 8px;
}
.notif-mute-scoped {
  display: flex;
  align-items: center;
  gap: 12px;
  min-width: 0;
  padding: 8px 12px;
  border: 1px solid var(--border);
  border-radius: 8px;
}
.notif-mute-scoped__text {
  flex: 1;
  min-width: 0;
  overflow-wrap: anywhere;
  color: var(--muted);
  font-size: 13px;
}
.notif-mute-restore {
  flex: none;
  min-height: var(--ctl-h);
  padding: 0 12px;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--surface-2);
  color: var(--text);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}
</style>