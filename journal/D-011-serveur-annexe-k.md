# D-011 — Serveur d'exécution distante : découpage et gestion des erreurs

| Champ | Valeur |
|-------|--------|
| Identifiant | D-011 |
| Date | 2026-12-19 |
| Auteurs | Brouillon rédigé avec Cline à la demande de Vincent ; validation de l'équipe en attente |
| Statut | `proposée` |
| Commits | Aucun |
| Clauses | K.2–K.8 ; README §2–§3 ; D-004, D-008 |

## 1. Contexte

`src/net.rs` ne contient encore que sa documentation. La sous-commande obligatoire
`palestre exec --listen <adresse>` (README §2) répond « serveur non encore implémenté ».
L'annexe K est normative et les implémentations doivent interopérer dans les deux sens ;
le serveur est séquentiel par défaut (README §2–§3).

Il faut décider quatre choses avant d'écrire le serveur :

1. le découpage du module (cadrage, messages, machine d'états, adaptateur `Env`) ;
2. la représentation des sessions et leur identifiant, opaque pour le client (K.4) ;
3. la gestion des erreurs de K.8, en particulier quelles erreurs ferment la connexion ;
4. la stratégie de tampons, pour respecter l'absence d'allocation pendant les rappels
   (`Env`, D-004) et les bornes de `len` vérifiées avant allocation (K.2).

## 2. Options envisagées

### Option A — Tout dans `src/net.rs`

Cadrage, messages, machine d'états, boucle serveur et `RemoteEnv` dans un seul fichier,
avec des fonctions privées.

* **Pour** : le plus court à écrire et à défendre ; un seul fichier à naviguer.
* **Contre** : environ 600 lignes mêlant I/O, JSON et protocole ; les tests unitaires du
  cadrage et des messages n'ont pas d'accès naturel sans socket ou sans exposer le privé.

### Option B — Découpage en sous-modules

`src/net.rs` reste la racine du module (déclaration `mod` et `pub use`) et s'appuie sur :

* `src/net/frame.rs` — K.2, cadrage et bornes ;
* `src/net/message.rs` — K.3, messages JSON, codes K.8 et validation ;
* `src/net/server.rs` — K.4, machine d'états par connexion, `serve` et `serve_listener` ;
* `src/net/env.rs` — K.6, `RemoteEnv` implémentant `Env`.

* **Pour** : chaque partie correspond à une clause et se teste isolément (cadrage et messages
  sans socket ; serveur avec un client TCP indépendant) ; la séparation format / protocole /
  I/O est lisible en soutenance.
* **Contre** : quatre fichiers au lieu d'un, plus de navigation ; une petite API interne
  (`pub(crate)`) à documenter.

### Option C — Ajouter un trait `Transport`

Abstraire `Read + Write` derrière un trait pour tester la machine d'états sans socket.

* **Pour** : tests rapides et en mémoire.
* **Contre** : une abstraction de plus à justifier ; les tests sur `TcpListener` avec un port
  éphémère `127.0.0.1:0` et un thread client suffisent et testent le vrai transport.

## 3. Ce que l'assistant IA a proposé

Cline a proposé l'**option B** et l'a implémentée. Points du contrat retenus :

* **Cadrage** : en-tête de 5 octets (`type` puis `len` `u32` gros-boutiste). `type` hors de
  `0x11..=0x1D` et `len` hors borne sont refusés **avant** de lire ou de réserver la charge
  utile ; ces deux cas valent `bad_frame`, puis fermeture. Une fin de flux propre ou une trame
  tronquée par une coupure ferme la connexion **sans** `ERROR` (K.8).
* **Messages** : structs `serde` dédiées ; `ErrorCode` à huit variantes avec `closes()` faux
  uniquement pour `too_many_sessions` et `no_such_session` ; identifiant de session validé
  (1 à 64 caractères `[A-Za-z0-9_-]`, K.4) ; `mem` exactement 256 valeurs ;
  `budget` dans `1..=65535` ; `SENSED` porte `value` **ou** `fault`, jamais les deux, et
  `BadHeader` y est refusé (K.3) ; `pbc_sha256` en hexadécimal minuscule sur 64 caractères.
* **Sessions** : compteur décimal à partir de `1` (identifiant opaque, K.4), au plus 16 par
  connexion (`sessions_max` annoncé dans `READY`) ; une session porte son identifiant et son
  `Program`, reste chargée jusqu'à la fermeture et un `EXEC` ne la détruit pas.
* **États** : `Greeting` n'accepte que `OPEN` ; `Idle` accepte `SUBMIT` et `EXEC` ; pendant
  `EXEC`, seul le rappel en cours est lu par `RemoteEnv`, une autre trame valide donnant
  `unexpected_message` puis fermeture (K.4).
* **Ordre de validation d'`EXEC`** : JSON, format de session, longueur de `mem`, `budget`,
  puis existence de la session. Les erreurs `bad_memory` et `bad_budget` ferment donc la
  connexion même si la session est inconnue.
* **Tampons** : `recv_buf` préalloué à la borne client (98 307 octets), `send_buf` réservé
  avant chaque `EXEC` à la taille maximale du `RESULT` (`(256 + budget) × 21 + 1024` octets,
  plafonné à la borne serveur). Sur le chemin nominal, les rappels n'allouent pas ;
  `serde_json` est utilisé pour le réseau, jamais dans la boucle interne de la VM.
* **Serveur** : boucle séquentielle dans `serve(addr)` ; une erreur sur une connexion la ferme
  et le serveur continue ; `main.rs` parse l'adresse en `SocketAddr` sans `unwrap`.
* **Tests** : tests unitaires du cadrage et des messages dans les modules ; test d'intégration
  `tests/net_server.rs` avec un client TCP indépendant couvrant le chemin nominal, les huit
  codes K.8, la politique de fermeture, les rappels et la troncature.

### Validation effectuée

Commandes lancées sur Ubuntu 26.04 avec `cargo 1.93.1`, `rustfmt 1.8.0`, `clippy 0.1.93` :

| Commande | Résultat |
|---|---|
| `cargo fmt --check` | exit `0` |
| `cargo clippy --all-targets -- -D warnings` | exit `0`, aucun avertissement |
| `cargo test` | exit `0`, **121 tests**, 0 échec |
| `cargo run -- exec --listen 127.0.0.1:0` | le serveur écoute (arrêté par `timeout`) |
| `cargo run -- exec --listen not-an-addr` | erreur d'adresse, code de sortie `1` |

Détail : 93 tests unitaires dans `src/lib.rs` (dont 8 pour `net::frame` et 9 pour
`net::message`), 23 tests d'intégration dans `tests/net_server.rs`, et les 7 tests
d'intégration existants (corpus inclus, 65 cas). Le harnais `corpus_run` reste vert.

Ce qui n'a pas été vérifié à ce stade : l'interopérabilité réelle avec un client ou un
serveur d'un autre groupe (jalon J4), et le comportement face à un client qui se tait au
milieu d'un rappel au-delà de la coupure de socket.

## 4. Ce que nous avons décidé, et pourquoi

**Proposition à valider par l'équipe — aucune adoption humaine consignée à ce stade.**
L'implémentation retient l'**option B** : la racine `src/net.rs` déclare `frame`, `message`,
`server` et `env` ; l'API publique se limite à `serve` et `serve_listener`.

Raisons (formulées par l'assistant, à reprendre par Vincent en soutenance) :

* chaque sous-module correspond à une clause (K.2, K.3/K.8, K.4, K.6) et se teste isolément ;
* la politique de fermeture de K.8 est concentrée dans `ErrorCode::closes()`, donc vérifiable
  par un test unique ;
* les bornes de `len` sont vérifiées avant toute lecture ou allocation du payload (K.2) ;
* aucune dépendance nouvelle : `serde_json`, `sha2` et `thiserror` étaient déjà autorisées ;
* les tampons sont réservés avant le tour, conformément à D-004 et au README §3.

Fichiers modifiés : `src/net.rs`, `src/net/frame.rs`, `src/net/message.rs`,
`src/net/server.rs`, `src/net/env.rs`, `src/main.rs`, `tests/net_server.rs`.
L'index `journal/README.md` reçoit la ligne D-011.

Validation humaine : _noms, date de la validation par l'équipe et réserves éventuelles, à
consigner ici._

## 5. Ce qui nous ferait changer d'avis

* Besoin réel d'un client K réutilisable depuis la bibliothèque (J4, `palestre replay`) :
  ajouter un module `client` avec son propre ADR, sans élargir `server`.
* Bonus `serveur concurrent` entrepris : un thread par connexion en `std` seul, sans état
  partagé ; les transcripts et `RESULT` doivent rester identiques octet pour octet.
* Mesure montrant que `serde_json` alloue encore sur le chemin des rappels : écrire les trames
  de rappel à la main dans un tampon fixe, ou adopter un `serde_json` sans allocation.
* Ambiguïté d'ordre de validation révélée à J4 (par exemple `bad_memory` avec une session
  inconnue) : réviser l'ordre documenté ci-dessus plutôt que le dissimuler.
* Un cas caché qui attend un identifiant de session autre qu'un compteur : K.4 le dit opaque,
  mais le choix devra être justifié dans une révision.

## Révisions

_(aucune ; entrée ouverte avant l'implémentation du serveur)_

