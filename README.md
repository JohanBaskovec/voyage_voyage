# Voyage Voyage

Notre carnet de voyage à travers la France : une appli Android enregistre
notre trajet, un serveur Rust le stocke, et un site public l'affiche sur une
carte.

```
android/   Appli Android (Kotlin, Jetpack Compose)
backend/   Serveur et site public (Rust : Axum, SQLite, MapLibre)
deploy/    Le serveur sur le VPS : mise en ligne, comptes, sauvegardes
```

## Étape 1 : le suivi GPS et la carte (fait)

**Appli Android**
- Connexion avec identifiant et mot de passe, une seule fois. Le jeton est
  chiffré par le Keystore du téléphone.
- Enregistrement de la position en arrière-plan, écran éteint, avec trois
  modes : *Économe* (≈ 250 m), *Normal* (≈ 100 m) et *Précis* (≈ 25 m).
- Tout est d'abord stocké sur le téléphone (Room), puis envoyé au serveur dès
  qu'il y a du réseau (WorkManager). Rien n'est perdu hors connexion.
- Redémarrage automatique après un redémarrage du téléphone ou une mise à jour.
- Liste des appareils connectés, avec déconnexion à distance si un téléphone
  est perdu.
- Aide pour les autorisations : position « Toujours », notifications,
  exemption d'économie de batterie, activité physique.
- **Détection d'activité** (facultative, autorisation « Activité physique ») :
  quand le téléphone est immobile, le GPS passe au ralenti (une position
  Wi-Fi toutes les 5 minutes, sauts de moins de 300 m ignorés). Si une
  position arrive à plus de 1 km pendant la pause (téléphone posé dans un
  train), le rythme normal reprend. Chaque point est envoyé avec l'activité
  (immobile, à pied, vélo, véhicule).

**Serveur et site**
- API pour l'appli : connexion, envoi des points (sans doublons), appareils.
- Mots de passe hachés en Argon2id, jetons stockés sous forme d'empreinte
  SHA-256, limite de 10 essais de connexion par quart d'heure.
- Site public en français et en anglais : carte OpenStreetMap (tuiles
  OpenFreeMap), trajet du départ à aujourd'hui, kilomètres, jours de
  route, dernière position connue.
- **Lecture du tracé** : la couleur dit comment nous avancions (à pied, à
  vélo, en voiture ou bus, en TGV), d'après l'activité du téléphone ou la
  vitesse ; les changements trop courts (un feu rouge, une côte à pied) sont
  lissés. Les **trous** (plus de 5 minutes sans position, sur une distance
  qu'on n'aurait pas pu couvrir à notre allure : tunnel, téléphone éteint)
  sont en pointillés. Une **tente** marque chaque endroit où nous avons
  dormi (plusieurs nuits au même endroit : une seule tente). Toucher le
  tracé ou une barre du graphique ouvre la **vue du jour**, avec les flèches
  pour passer au jour d'avant ou d'après.
- **Dénivelé** : les mètres montés à pied et à vélo, par jour et en tout,
  d'après l'altitude du terrain que Valhalla donne le long du tracé recalé
  (tuiles d'altitude installées avec sa carte, voir le dépôt `server`). Un
  échantillon tous les 30 m, lissé (le modèle de terrain voit aussi les
  arbres et les toits) ; en voiture et en train, il ne dit rien de nos
  efforts et les tunnels le fausseraient. Chaque morceau est mesuré une fois
  et gardé dans la base ; sans altitudes, le site n'affiche simplement pas
  de dénivelé.
- **Délai de publication** (48 h par défaut, réglable depuis l'appli avec un curseur, de « immédiat » à une semaine), et **zones floues** jamais publiées.
- Nettoyage du tracé : points imprécis, sauts GPS, simplification, et
  **bruit à l'arrêt** : à l'intérieur, le Wi-Fi place le téléphone jusqu'à
  quelques centaines de mètres autour de sa vraie position. Un arrêt
  (10 minutes dans 250 m, points qui sautent dans tous les sens) devient un
  seul point, à sa position médiane ; les pics aller-retour sont retirés ; la
  vitesse GPS et l'activité du téléphone servent d'arbitres (un point qui
  roule vraiment n'est jamais retiré). Le filtre s'applique aussi aux points
  déjà enregistrés : 30 h de bruit simulé passaient de ≈ 47 km à 0 m.
- **Tracé sur les chemins** : entre deux points GPS, le site dessine la rue,
  le chemin ou la route suivis plutôt qu'une ligne droite à travers les
  bâtiments. Le serveur demande le recalage à
  [Valhalla](https://github.com/valhalla/valhalla), installé sur le VPS
  avec la carte OpenStreetMap de la France (`VOYAGE_VALHALLA_URL`). Le
  mode de déplacement (à pied, à vélo, en voiture) vient de l'activité du
  téléphone, sinon de la vitesse. La ligne droite reste quand il n'y a pas
  de chemin (forêt, plage, champ : Valhalla ne trouve rien, ou un détour
  absurde), en train ou en avion, après un trou d'enregistrement, ou quand
  la position recalée est trop loin du point GPS. Chaque morceau est
  calculé une fois et gardé dans la base ; sans Valhalla, le site garde les
  lignes droites et rattrape le retard quand il revient. Les kilomètres
  comptent le chemin suivi.
- Sauvegarde quotidienne et cohérente de la base (`VACUUM INTO`).

## Étape 2 : les posts (fait)

- Dans l'appli, « Écrire un post » : photos (jusqu'à 30), titre, texte avec
  une barre de mise en forme (gras, italique, titre, liste, citation, lien),
  lieu choisi en déplaçant une carte sous une épingle, date, et « publier tout
  de suite » pour passer outre le délai.
- Tout est enregistré sur le téléphone d'abord, puis envoyé dès qu'il y a du
  réseau. Les posts de l'autre téléphone apparaissent aussi, et chacun peut
  corriger ceux de l'autre.
- Photos réduites sur le téléphone (2560 px) puis sur le serveur (2048 px et
  vignette), remises à l'endroit, **sans métadonnées** : la position GPS
  cachée dans les photos n'est jamais publiée.
- Sur le site : vignettes sur la carte, regroupées quand elles se
  chevauchent ; panneau de lecture avec galerie et photo en grand ; chaque
  post a son lien (`/fr/p/12`) avec aperçu pour WhatsApp et compagnie.
- Les photos sont dans `/var/lib/voyage/media` : pensez à les inclure dans
  vos copies, en plus de la base.

## Étape 3 : les vidéos (fait)

- Vidéos courtes (5 minutes au plus) ajoutées à un post comme les photos.
  Le téléphone les compresse avant l'envoi : 720p, H.264 à 4 Mbit/s,
  environ 30 Mo par minute, lisibles dans tous les navigateurs (les vidéos
  HDR sont converties).
- Envoi par morceaux de 4 Mo : après une coupure, l'envoi reprend là où il
  s'était arrêté. Ça contourne aussi la limite de 100 Mo de Cloudflare.
- Sur le site : vidéos dans la galerie avec leur durée, lecture dans la
  visionneuse, possibilité d'avancer dans la vidéo (requêtes partielles,
  indispensables pour Safari).
- Vidéos longues : sur YouTube. Un lien YouTube seul sur sa ligne devient un
  lecteur, chargé seulement quand on appuie dessus (youtube-nocookie.com).

## Étape 4 : vos proches (fait)

- **Invitations** : dans l'appli, *Nos proches → Invitations et comptes →
  Inviter quelqu'un* crée un lien à usage unique (valable 30 jours), à
  envoyer par SMS ou messagerie. La personne choisit son nom, son identifiant
  et son mot de passe. Pas d'e-mail.
- **Mot de passe oublié** : depuis la même page, « Lien mot de passe » crée un
  lien (7 jours) pour en choisir un nouveau. Toutes ses sessions sont fermées.
- **Bloquer** un compte : déconnecté partout, ne peut plus se connecter, ses
  commentaires disparaissent du site. Réversible, rien n'est supprimé.
- **Commentaires** : sous chaque post publié, visibles par tous, écrits par
  vos invités. Dans l'appli, *Commentaires* montre les derniers, avec ceux
  qui sont nouveaux ; vous pouvez y répondre ou en supprimer.
- **Messages** : privés, entre un invité et vous deux (*Nous écrire* sur le
  site, *Messages* dans l'appli). Vous les lisez et y répondez tous les deux.
- Sur le site, chaque invité a une page *Mon compte* (nom affiché, mot de
  passe, déconnexion, suppression du compte avec ses commentaires et
  messages).
- Sécurité : la session du site est un cookie `HttpOnly`, chaque requête qui
  modifie quelque chose doit venir du site lui-même (contrôle de l'origine),
  le jeton d'un lien d'invitation est dans le `#` de l'URL (jamais envoyé
  dans les journaux du serveur) et seule son empreinte est stockée.

## Étape 5 : statistiques et départements (fait)

- **Le voyage en chiffres** : sur le site (lien *Statistiques* de la carte)
  et sur l'accueil de l'appli. Jours de route, kilomètres, départements,
  posts, photos et vidéos, un graphique des kilomètres par jour (sur le site,
  toucher une barre montre le trajet de ce jour-là) et des records : plus
  longue journée, plus long séjour, point le plus haut, points extrêmes.
- **Carte des départements** : bouton *Départements* sur le site. En jaune
  ceux traversés, en terre cuite ceux où vous avez dormi, c'est-à-dire où
  vous étiez à 3 h du matin. Une nuit ne compte que si le téléphone a
  enregistré une position dans les 24 h qui précèdent et que le trajet
  continue après.
- Tout est calculé à partir des positions **déjà publiées** (même délai que
  le trajet) ; les zones floues ne comptent pas (sauf pour les kilomètres,
  qui ne disent pas où vous êtes). L'altitude du GPS est approximative.
- **Date de départ** (accueil de l'appli) : les positions d'avant (vos
  essais) disparaissent de la carte et des statistiques, et le jour 1 est
  cette date. Elles restent sur le serveur : effacer la date les fait revenir.
- **Notifications** dans l'appli : un message d'un proche (une notification
  par personne, qui ouvre la conversation) ou de nouveaux commentaires (qui
  ouvrent l'écran Commentaires). Rien n'est notifié deux fois, ni ce que vous
  avez déjà vu dans l'appli ; quand l'un de vous deux lit une conversation,
  sa notification disparaît aussi chez l'autre. Le téléphone demande au
  serveur à chaque synchronisation, environ toutes les 15 minutes (Android
  peut retarder un peu quand le téléphone dort), sans service Google. Les
  deux catégories se règlent séparément dans les réglages Android de l'appli.
- Contours des départements : IGN Admin Express (Licence ouverte), version
  simplifiée de [france-geojson](https://github.com/gregoiredavid/france-geojson),
  dans `backend/static/departements.geojson`.

## Installer le serveur

GitHub compile le serveur depuis la branche `dev` ; le VPS va le chercher, et
la mise en ligne se fait à la main avec `deploy-live voyage`. Voir
[deploy/README.md](deploy/README.md).

## Installer l'appli sur vos téléphones

1. Sur GitHub, onglet **Actions**, workflow **Android** : ouvrez la dernière
   exécution réussie et téléchargez l'artefact `voyage-apk`.
2. Copiez l'APK sur le téléphone et ouvrez-le. Android demande d'autoriser
   l'installation depuis cette source.
3. Ouvrez l'appli, connectez-vous, puis suivez la carte « Pour un
   enregistrement fiable ».

### Clé de signature (à faire une fois)

Android n'installe une mise à jour que si elle est signée avec **la même
clé** que la version installée. Le plus simple, depuis Termux ou un
ordinateur (avec `gh` connecté, comme pour le serveur) :

```bash
bash android/signing-setup.sh
```

Il n'utilise qu'OpenSSL, déjà présent dans Termux : pas besoin de Java.

Le script crée la clé, remplit les quatre secrets GitHub et dépose une copie
de sauvegarde (`voyage-keystore.txt`) à ranger, avec le mot de passe, dans
votre gestionnaire de mots de passe.

Pour le faire à la main, créez une clé une fois pour toutes :

```bash
keytool -genkeypair -keystore voyage.jks -alias voyage -keyalg RSA -keysize 4096 -validity 10000
```

Puis, dans les réglages du dépôt GitHub (*Settings → Secrets and variables →
Actions*), ajoutez quatre secrets :

| Secret | Valeur |
|---|---|
| `VOYAGE_KEYSTORE_BASE64` | le résultat de `base64 -w0 voyage.jks` |
| `VOYAGE_KEYSTORE_PASSWORD` | le mot de passe du keystore |
| `VOYAGE_KEY_ALIAS` | `voyage` |
| `VOYAGE_KEY_PASSWORD` | le mot de passe de la clé |

Gardez `voyage.jks` et ses mots de passe en lieu sûr (gestionnaire de mots de
passe). Sans clé configurée, la CI produit un APK de debug, signé avec une clé
qui change à chaque build : pratique pour essayer, pas pour le voyage.

## Développement

```bash
cd backend
eval "$(tests/valhalla.sh)"   # facultatif : Valhalla de test (Docker)
cargo test
cargo run -- user add johan --display-name Johan   # crée ./data/voyage.sqlite
cargo run -- serve                                  # http://127.0.0.1:8080
```

Sans `VOYAGE_TEST_VALHALLA`, le test du tracé sur les chemins
(`tests/matching.rs`) est sauté ; la CI lance toujours Valhalla, sur la
petite carte du Liechtenstein qui sert aux tests de Valhalla.

Les tests du site (Playwright, dans un vrai Chromium) lancent eux-mêmes un
serveur vierge sur le port 8099 (`e2e/start-server.sh`, deux comptes
`johan` et `lea`, mot de passe « un mot de passe solide ») :

```bash
cd backend && cargo build && cd ../e2e
npm ci
npx playwright test
```

Les tests de l'appli tournent sur l'ordinateur (Robolectric). La migration
de la base, les réglages et la synchronisation des posts sont testés ; ceux
qui parlent au serveur (`ApiClientContractTest`, `PostSyncTest`) ont besoin
d'un serveur de test et sont ignorés sinon :

```bash
bash e2e/start-server.sh &
cd android
VOYAGE_TEST_SERVER=http://127.0.0.1:8099 VOYAGE_TEST_USER=johan \
  VOYAGE_TEST_PASSWORD='un mot de passe solide' ./gradlew lintDebug testDebugUnitTest
```

La CI fait tout ça à chaque push : un test qui échoue bloque le déploiement
du serveur, et le rapport est joint au run (`rapport-tests-site`,
`rapport-tests-appli`).

Pour créer un compte sans saisie interactive :
`echo '<mot de passe>' | voyage user add <nom> --password-stdin`.

La version de debug de l'appli (`fr.johanbaskovec.voyage.debug`) peut être
installée à côté de la vraie et accepte un serveur en HTTP simple.

## Prochaines étapes

Les cinq étapes prévues sont faites. Avant le départ : choisir la date de
départ dans l'appli, remettre le délai de publication à 48 h et supprimer
les posts de test.
