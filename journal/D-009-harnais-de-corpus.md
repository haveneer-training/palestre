# D-009 — Harnais de corpus : où il vit et comment il rejoue un cas

| Champ       | Valeur                                                                         |
|-------------|--------------------------------------------------------------------------------|
| Identifiant | D-009                                                                          |
| Date        | 2026-12-02                                                                     |
| Auteurs     | Proposition Claude Code à la demande de Sylvain ; revue humaine en attente     |
| Statut      | `proposée`                                                                     |
| Commits     | Aucun                                                                          |
| Clauses     | `corpus/FORMAT.md` (« Rejouer un cas »), K.5, K.9, B.5 ; README §3 (pas d'`unwrap` hors tests) |

## 1. Contexte

La machine (`vm`, D-004 à D-008) est sur `master`. Il manque le harnais qui exécute chacun des 65 cas du corpus et
le compare à `expected.json`, dans l'ordre imposé : rappels → `gas_used` → `fault` → `act` → `trace` → `mem`.
Il faut décider (1) où vit la lecture de `expected.json`, (2) où vivent le faux environnement qui rejoue les
réponses et la comparaison, (3) la forme du rapport d'écart. La suite du projet en dépend : la journée J4 rejouera
les mêmes cas contre le serveur K d'autres groupes, et le README §3 interdit `unwrap`/`expect` dans le code de
bibliothèque, pas dans les tests.

Le harnais doit : rendre `mem` dense (`Exec.mem` l'est déjà), vérifier à chaque rappel que la question posée est
celle du transcript (`call`, `k`, `kind`, `arg`), vérifier à la fin que tous les rappels ont été posés, et traiter
à part les refus de chargement (`load_error`, pas d'`expected.json`).

## 2. Options envisagées

### Option A — Tout dans `tests/`

`tests/corpus_run.rs` et `tests/common/mod.rs` lisent `expected.json` (`serde_json::Value` ou structs locales),
définissent un `ScriptedEnv` qui implémente `Env`, comparent et `assert!`. `src/corpus.rs` ne change pas.

* Pour : le plus petit code à défendre ; `unwrap` toléré ; aucune API publique nouvelle.
* Contre : rien n'est réutilisable par une sous-commande `palestre replay`/`run` ni par un client qui rejouerait un
  cas contre un serveur K distant (J4) ; la lecture de `expected.json` serait dupliquée plus tard.

### Option B — Tout dans la bibliothèque (`corpus::expected` + `corpus::replay`)

Structs `#[derive(Deserialize)]` pour `expected.json`, `ScriptedEnv`, fonction `replay(&Case, &Program) -> Result<(), Divergence>`
avec un `enum Divergence` typé (un variant par champ, dans l'ordre de comparaison). `tests/` ne fait qu'itérer.

* Pour : réutilisable par le CLI et par J4 ; erreurs typées, rapport d'écart exact.
* Contre : plus de surface publique, soumise aux règles strictes (pas d'`unwrap`, pas d'indexation non vérifiée) ;
  plus de code à expliquer en soutenance pour un besoin qui n'existe pas encore.

### Option C — Découpage : lecture en bibliothèque, rejeu dans `tests/`

Les types `Expected`/`ExpectedExec`/`ExpectedCall`/`ExpectedResult` et leur lecture (`serde_json`) vont dans
`src/corpus.rs`, à côté de `Case` (c'est ce que prévoit `team/sylvain.md`). Le `ScriptedEnv` et la comparaison
restent dans `tests/common/`. Si J4 en a besoin, on promeut le rejeu en bibliothèque, avec son propre ADR.

* Pour : le format de `expected.json` vit à un seul endroit, avec `Case` ; la partie jetable (comparaison) reste
  du code de test ; on n'investit dans l'API publique que pour ce qui est déjà demandé.
* Contre : deux emplacements à connaître ; la promotion ultérieure du rejeu sera un petit refactor.

## 3. Ce que l'assistant IA a proposé

Claude Code a lu `corpus/FORMAT.md`, `src/corpus.rs`, `src/vm.rs` (trait `Env`, `Machine::run`, `TurnResult`) et
`tests/corpus_cases.rs`, puis a présenté les options A, B et C ci-dessus, en recommandant **C**. Aucun code n'a été
écrit. Points relevés pour la mise en œuvre, quelle que soit l'option :

* `Env::sense` rend `Result<Result<i64, Fault>, Error>` : `Answer::SenseFault(f)` devient `Ok(Err(f))`, et une
  question qui ne correspond pas au transcript devient l'erreur technique `Error` (jamais une faute de tour).
* L'ordre de comparaison est respecté en deux temps : la divergence de rappel se détecte à l'appel (ou à la fin
  si des rappels manquent), avant que `gas_used` soit regardé.
* Les cas `load_error` (refus de chargement) se rejouent sans machine : le chargeur doit rendre la faute annoncée.
* `TurnResult` emprunte la trace et la mémoire : copier ce qu'il faut comparer avant de réutiliser la `Machine`.

Non vérifié à ce stade : que les 65 cas passent. C'est le but du harnais.

## 4. Ce que nous avons décidé, et pourquoi

**Option C retenue par Sylvain le 2026-12-02**, en réponse à la question posée par l'assistant (A, B ou C, avec C
recommandée). Shany et Vincent n'ont pas encore relu ce choix : il reste à leur soumettre.

Raisons (formulées par l'assistant, que Sylvain doit pouvoir reprendre à son compte en soutenance) :

* le format de `expected.json` vit à côté de `Case`, au même endroit que celui de `case.toml`, comme le prévoit
  `team/sylvain.md` ; un futur `palestre replay` ou un client de J4 le réutilisera sans le réécrire ;
* le faux environnement (`ScriptedEnv`) et la comparaison restent du code de test : `unwrap` et `assert!` y sont
  permis, et on n'ajoute aucune API publique avant qu'un besoin réel existe ;
* le code de bibliothèque ajouté se limite à `serde` (`#[derive(Deserialize)]`) et à une fonction `Expected::load`,
  sans `unwrap` ni indexation (README §3).

Mise en œuvre et écart avec le texte de l'option C : le rejeu est dans `tests/corpus_run.rs` et non dans
`tests/common/`. Placé dans `common/`, ce code, utilisé par un seul fichier de test, aurait produit des alertes
`dead_code` sous `clippy -D warnings` dans `corpus_load.rs` et `corpus_cases.rs`.

Résultat constaté : les 65 cas passent, et un test vérifie que le harnais signale un écart de `gas_used`, de
`trace` ou de `mem` sur le bon champ. Ils sont passés du premier coup ; une relecture humaine d'un cas reste utile.

Validation humaine : _noms, date de la validation par l'équipe et réserves éventuelles, à consigner ici._

## 5. Ce qui nous ferait changer d'avis

* Besoin réel de rejouer un cas depuis le CLI ou contre un serveur K distant à J4 : le rejeu devrait alors être
  promu en bibliothèque (option B), avec son propre ADR.
* Duplication de la lecture d'`expected.json` constatée ailleurs (arène, serveur) : signe que son emplacement est
  mal choisi.
* Un cas du corpus qui ne se laisse pas exprimer par `ScriptedEnv` (par exemple une réponse qui dépend d'un état) :
  le faux environnement serait alors trop simple.

## Révisions

_(vide tant que le statut n'est pas `révisée` ou `abandonnée`)_
