<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { ApiError, createApiClient } from '../../api/client';
import NotificationMutes from './NotificationMutes.vue';
import SshKeySection from './SshKeySection.vue';
import UserSecretsSection from './UserSecretsSection.vue';

interface Me {
  email: string;
  k8s_owner_name: string | null;
}

const client = createApiClient();
const me = ref<Me | null>(null);
const error = ref<string | null>(null);
const loading = ref(true);

onMounted(async () => {
  try {
    me.value = await client.get<Me>('/api/me');
  } catch (e) {
    error.value = e instanceof ApiError ? e.message : String(e);
  } finally {
    loading.value = false;
  }
});
</script>

<template>
  <div class="card" v-if="loading">
    <div class="skeleton" />
    <div class="skeleton short" />
    <div class="skeleton short" />
  </div>
  <div v-else class="account">
    <div class="card" v-if="error" role="alert">
      <p class="error-text">{{ error }}</p>
    </div>
    <template v-else-if="me">
      <section class="profile" aria-label="Profil">
        <h2 class="profile__title">Profil</h2>
        <dl class="profile__list">
          <dt>E-mail</dt>
          <dd>{{ me.email }}</dd>
          <dt>Owner Kubernetes</dt>
          <dd>{{ me.k8s_owner_name ?? 'pas encore provisionné' }}</dd>
        </dl>
      </section>
      <!-- Section « Clé SSH » : contrat frontend/src/frontend.sdd, Scenario
           « clé SSH au compte » (tâche 0.2.0) ; routes app/src/api/me.sdd. -->
      <SshKeySection />
      <!-- Section « Notifications » (coupures) : contrat ../shell/notifications.sdd,
           `Exposes` « NotificationMutes ». -->
      <NotificationMutes />
      <!-- Section « Mes jetons » (jeton personnel par référence de fournisseur) :
           contrat app/src/user_secrets.sdd, Scenario « section des paramètres ». -->
      <UserSecretsSection />
    </template>
  </div>
</template>

<style scoped>
.account {
  display: flex;
  flex-direction: column;
  gap: 16px;
  max-width: 760px;
}

/* Même panneau que les sections voisines (Clé SSH, Notifications, Mes jetons). */
.card,
.profile {
  display: grid;
  gap: 12px;
  max-width: 760px;
  padding: 20px 24px;
  background: var(--surface);
  border: 1px solid var(--border);
  border-radius: 10px;
  color: var(--text);
}

.profile__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}

.profile__list {
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 8px 24px;
  margin: 0;
  font-size: 13px;
}

.profile__list dt {
  color: var(--muted);
}

.profile__list dd {
  margin: 0;
  overflow-wrap: anywhere;
}

.skeleton {
  height: 16px;
  border-radius: 4px;
  background: linear-gradient(90deg, var(--surface) 25%, var(--surface-2) 50%, var(--surface) 75%);
  background-size: 200% 100%;
  animation: shimmer 1.5s infinite;
}
.skeleton.short {
  width: 60%;
}

.error-text {
  color: var(--err);
  font-size: 13px;
  margin: 0;
}
</style>