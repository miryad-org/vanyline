---
name: vanyline-ajouter-modele
description: Ajouter un fournisseur de modèles (API compatible OpenAI) et un profil qui désigne un de ses modèles.
---

# Ajouter un modèle

Deux écritures, dans cet ordre. Le secret n'est JAMAIS écrit : `auth` est le NOM d'un secret (`VNL_SECRET_<NOM>`) que
l'utilisateur dépose lui-même ; sans clé, `auth: ()`.

```rhai
G_resources::create("lymaille_providers", #{
    provider: #{ name: "maison", kind: "openai", address: "http://llm.exemple.svc:8080/v1", auth: (), level: "user" }
})
```

```rhai
G_resources::create("lymaille_profiles", #{
    profile: #{ name: "qwen-rapide", provider: "maison", model: "qwen3-8b" }
})
```

Fournisseurs et profils sont réservés aux administrateurs : si l'écriture est refusée, dis-le à l'utilisateur et ne contourne pas.
