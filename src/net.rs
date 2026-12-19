//! Protocole d'exécution distante — annexe K.
//!
//! Le module est découpé en quatre responsabilités :
//!
//! * `frame` — le cadrage K.2 : `type` (1 octet), `len` (`u32` gros-boutiste), `payload`,
//!   avec les bornes de `len` vérifiées **avant toute allocation** ;
//! * `message` — les treize messages de K.3 (JSON, sauf `SUBMIT` en octets bruts), les
//!   codes d'erreur de K.8 et leur politique de fermeture, la validation des champs ;
//! * `server` — la machine d'états par connexion de K.4 (`Greeting` → `Idle` ⇄ `Executing`)
//!   et la boucle séquentielle de [`serve`] ;
//! * `env` — `RemoteEnv`, qui implémente le trait `Env` de la VM et pose les rappels
//!   `SENSE`, `ACT` et `RAND` vers le client (K.6).
//!
//! Le serveur est séquentiel : une connexion est servie à la fois, sur un seul thread
//! (README §2). Aucun choix n'est fait côté serveur : `SENSE`, `ACT` et `RAND` sont
//! délégués au client, et le `RESULT` ne dépend que de ce que le client a envoyé (K.5).

mod env;
mod frame;
mod message;
mod server;

pub use server::{serve, serve_listener};
