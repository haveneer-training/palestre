# Projet : Palestre — La machine à agents déterministe 🏛️⚙️

![AnticPalestre.png](assets/AnticPalestre.png)

## 📝 Historique des changements

* `Thu Sep 04 2026`: Version initiale pour les étudiants de 5IW et 5IBC.
* `Wed Oct 07 2026`: La concurrence côté serveur devient un bonus. Un serveur séquentiel est conforme (§2, §3, §5, §6).
* `Thu Oct 08 2026`: La soutenance invite chaque membre à raconter les échecs et impasses du projet, pas seulement ses
  réussites (§4, §5). Le corpus de tests publics est fourni en bytecode (§1).
* `Wed Dec 02 2026`: Ajout d'une alternative locale sans réseau à `palestre exec --listen <adresse>` :
  `palestre exec --in <chemin> --out <chemin>`, qui échange les messages de l'annexe K à travers deux fichiers (tubes
  nommés / FIFO), **une ligne `NOM JSON` par message** plutôt qu'en trames binaires (annexe K.0, K.2). Les deux formes
  sont équivalentes : chaque groupe choisit librement l'une ou l'autre (§1, §2, §4, §5). Le script
  `scripts/demo-exec.py` (Python standard, sans dépendance) lance votre binaire sous l'une des deux formes et rejoue le
  corpus public contre lui (§2).

## 🧩 1. Contexte et Objectifs

Bienvenue dans le projet **Palestre**. Vous allez implémenter une **machine virtuelle déterministe**, le **format
binaire** qu'elle exécute, et un **exécuteur** permettant d'exécuter des programmes agents via le protocole de
l'[annexe K](SPEC-PBC-v1.md#annexe-k) — en local à travers deux fichiers (`--in` / `--out`) ou via le réseau TCP
(`--listen`).
À l'échelle réduite, c'est exactement ce qui fait tourner un [*smart
contract*](https://ethereum.org/fr/developers/docs/smart-contracts/) ou une fonction *edge* : un bytecode,
une machine à pile, un compteur de gaz, un état, et un protocole d'exécution que toute implémentation correcte
doit reproduire à l'identique.

**La spécification est commune à tous les groupes.** C'est la contrainte centrale du projet : votre bytecode devra
tourner sur la machine d'un autre groupe, et votre serveur d'exécution devra produire exactement le même résultat,
les mêmes traces, les mêmes fautes et le même gaz consommé que ceux des autres groupes pour un programme donné.
Une divergence d'un seul bit ou d'une seule unité de gaz est ce que l'industrie appelle un [*consensus
bug*](https://github.com/bitcoin/bips/blob/master/bip-0050.mediawiki). Vous allez
en trouver — c'est le but.

Le sujet se compose de trois documents : le présent **`README.md`**, la spécification normative **[
`SPEC-PBC-v1.md`](SPEC-PBC-v1.md)** — en
cas de contradiction, c'est elle qui fait foi, lisez-la en entier avant d'écrire une ligne — et un **corpus de tests**,
fourni en bytecode `.pbc` déjà compilé, avec son `FORMAT.md`.
Chaque cas est une exécution de l'[annexe K](SPEC-PBC-v1.md#annexe-k) (programme, mémoire initiale, budget, réponses aux
rappels) et se rejoue contre tout serveur `palestre exec`. **Des cas cachés complètent ce corpus** et sortent le jour de
la soutenance.

### Pourquoi ce sujet pour vos deux filières

| Ce que vous écrivez              | Ce que ça devient en IBC       | Ce que ça devient en IW                                                          |
|----------------------------------|--------------------------------|----------------------------------------------------------------------------------|
| Bytecode `PBC`                   | bytecode EVM, eBPF de Solana   | bytecode WebAssembly                                                             |
| Budget de gaz par tour           | `gas limit`, coût d'exécution  | [quota CPU](https://vercel.com/docs/functions/limitations) d'une fonction *edge* |
| Empreinte et persistance d'état  | *state root*                   | idempotence et rejeu d'un pipeline                                               |
| Divergence entre implémentations | *consensus bug*, *chain split* | non-déterminisme d'un cache distribué                                            |
| Vérificateur de bytecode (bonus) | vérificateur EVM / eBPF        | validation d'un module WASM non fiable                                           |

**Le pont avec WebAssembly est plus direct que la métaphore.**
WASM est lui aussi une machine à pile ; son format binaire commence par un nombre magique (`\0asm`) suivi d'une version
et de sections typées, exactement comme l'en-tête
`PBC1` de l'[annexe A](SPEC-PBC-v1.md#annexe-a) ; son exécution est spécifiée pour être déterministe ; et les runtimes
qui l'hébergent mesurent le
travail effectué par un compteur — le *fuel* de `wasmtime` est le cousin de votre budget de gaz.

Deux points valent d'être retenus pour la suite.
D'abord, **tout module WASM est validé avant d'être exécuté** :
typage de la pile, cohérence des branchements, bornes mémoire.
C'est ce que fait le bonus « vérificateur statique » du §6, en miniature.
Ensuite, **WASM n'a pas de saut vers une adresse arbitraire** : son flot de contrôle est structuré en
blocs et en branchements relatifs, précisément pour que cette validation reste faisable en une passe linéaire.
`PBC v1` fait le choix inverse et l'assume ([annexe A.3](SPEC-PBC-v1.md#a3)) — vous découvrirez en implémentant le
vérificateur pourquoi
WASM, l'EVM avec son `JUMPDEST` et eBPF avec ses boucles bornées ont tous reculé devant le saut libre.

Enfin, l'écosystème WASM se valide comme votre projet : une **suite de tests de conformité commune** que chaque runtime
doit rejouer. C'est la même mécanique que la séance d'interopérabilité, à une autre échelle.

### Les piliers du projet

* **Souveraineté technique** : tout est développé *from scratch*, sauf les bibliothèques listées au §3. Le chargeur, le
  décodeur, l'assembleur, le moteur d'exécution et le protocole de l'[annexe K](SPEC-PBC-v1.md#annexe-k) sont écrits à
  la main.
* **Déterminisme** : c'est la propriété que tout le reste sert. Elle se démontre, elle ne se déclare pas.
* **Conformité** : la spécification normative fait foi. Lors de la soutenance, des tests automatisés confrontent vos
  programmes et vos exécuteurs à des cas de tests publics et cachés.
* **Interopérabilité** : à la séance d'interopérabilité (jalon J4), tous les groupes se croisent en salle : chaque
  bytecode contre chaque machine, chaque client contre chaque serveur.
* **Idiomes Rust** : une machine virtuelle est un cas d'école pour les `enum`, le *pattern matching* exhaustif, les
  types d'erreur typés, et l'arène d'indices plutôt que les références croisées.
* **Traçabilité des décisions** : le journal (§4) fait partie intégrante du livrable et sera évalué en détail.

### Les six invariants

Ils sont la spécification. Vous devez les garantir et savoir les **démontrer** :

1. **Déterminisme** — même bytecode, même état initial, même budget, mêmes réponses d'environnement ⇒ même trace,
   même état final, **et même gaz consommé**. Sur n'importe quelle machine, n'importe quel système, n'importe quelle
   implémentation conforme.
2. **Terminaison** — toute exécution s'arrête. Un agent qui épuise son budget de gaz est interrompu (`OutOfGas`).
3. **Atomicité du tour** — une faute annule les effets du tour sur l'agent et son état (mémoire).
   Ne sont pas annulés : le gaz consommé, la trace, et l'action tentée.
   La spécification est précise là-dessus ([annexe E.2](SPEC-PBC-v1.md#e2)) ; lisez-la deux fois.
4. **Isolation** — un agent ne peut lire ni écrire hors de sa mémoire (indices `0..=255`) et des bornes autorisées.
   Aucun dépassement n'est un `panic`.
5. **Absence de `panic`** — quelle que soit l'entrée, y compris une suite d'octets aléatoire, tronquée ou adversariale,
   la machine rend une erreur typée.
   Jamais un `panic`, jamais un débordement de pile natif, jamais une boucle infinie.
   Cet invariant se teste par *fuzzing*, pas par relecture.
6. **Coût annoncé** — le gaz consommé est fonction de la seule suite d'instructions exécutées. Jamais du temps écoulé,
   jamais de la machine hôte, jamais de la mémoire disponible.

---

## 🔍 2. Travail à réaliser

Le sujet fixe un **point de départ** — le bytecode `PBC`, décrit octet par octet par la spécification — et un
**objectif** — faire tourner ce bytecode : des agents exécutés par votre machine, exposée par le protocole de
l'[annexe K](SPEC-PBC-v1.md#annexe-k) (en local par `--in`/`--out` ou sur le réseau par `--listen`), avec le même
résultat, le même gaz et les mêmes rappels que chez tous les autres groupes. Entre les deux, il ne dit pas tout. Les
**étapes intermédiaires indispensables** —
représentations internes, outils de mise au point, harnais de test, agents d'essai, ordre dans lequel attaquer les
composants — sont à **identifier, concevoir et réaliser** par vous. Les jalons du §4 donnent un ordre d'avancement, pas
un plan de travail ; chacune de ces étapes est une décision, et a sa place dans votre journal.

Le socle obligatoire attendu de chaque groupe s'articule autour de **deux composants fondamentaux** :

1. **Le Format (`pbc`)** — chargeur robuste, décodage et validation du format binaire `.pbc` (magic `PBC1`, version `1`,
   table de constantes `i64`, code). Ingestion sécurisée : zéro `panic`, aucune allocation non bornée, détection
   immédiate des binaires tronqués ou invalides ([annexe A.2](SPEC-PBC-v1.md#a2)). L'architecture interne, le découpage
   en modules, les
   types et les API de manipulation du bytecode restent votre entière responsabilité d'ingénierie.

2. **L'Exécuteur (`exec`)** — moteur d'exécution PBC et service implémentant le protocole d'exécution
   défini dans l' **[annexe K](SPEC-PBC-v1.md#annexe-k)**, au choix par fichiers (`--in` / `--out`) ou en réseau TCP
   (`--listen`). Ce composant gère l'exécution du bytecode, la pile, la mémoire persistante,
   le prélèvement rigoureux du gaz (annexes [B](SPEC-PBC-v1.md#annexe-b) et [D](SPEC-PBC-v1.md#annexe-d)), et délègue au
   client les interactions avec l'extérieur (`SENSE`, `ACT`, `RAND`) par un système de rappels bidirectionnels.

### Spécification CLI minimale

Pour permettre l'évaluation automatisée, les tests d'interopérabilité et la confrontation entre projets, votre projet
**DOIT** obligatoirement exposer la sous-commande `palestre exec` sous **au moins l'une des deux formes suivantes**
(elles sont équivalentes pour la notation ; vous pouvez implémenter les deux) :

```bash
palestre exec --listen <adresse>            # réseau TCP (ex. 127.0.0.1:9000), trames binaires
palestre exec --in <chemin> --out <chemin>  # fichiers / tubes nommés (FIFO), sans réseau, une ligne par message
```

Les deux formes parlent **exactement le même protocole** défini dans l'[annexe K](SPEC-PBC-v1.md#annexe-k) (`OPEN`,
`SUBMIT`, `EXEC`, rappels `SENSE`/`ACT`/`RAND`, mêmes charges JSON) ; seuls le transport et, avec lui, le codage
([K.2](SPEC-PBC-v1.md#k2)) changent :

* **`--listen <adresse>`** démarre un serveur TCP sur l'adresse spécifiée, prêt à traiter les connexions. Les
  messages y voyagent en trames binaires : un octet de type, une longueur `u32` gros-boutiste, la charge.
* **`--in <chemin> --out <chemin>`** ne passe par aucun réseau : le processus traite **une seule connexion** de
  [K.4](SPEC-PBC-v1.md#k4) en ouvrant **`--in` en lecture d'abord**, puis **`--out` en écriture** (sans troncature —
  voir l'ordre d'ouverture normatif en [K.0](SPEC-PBC-v1.md#k0), indispensable pour éviter un interblocage sur des tubes
  nommés POSIX / `mkfifo`). Il lit les messages entrants depuis `--in`, écrit les messages sortants dans `--out`, puis se
  termine proprement sur EOF de `--in` ou sur une erreur fermant la connexion ([K.8](SPEC-PBC-v1.md#k8)). `stdout` et
  `stderr` restent entièrement libres pour vos diagnostics et journaux. (Sous Windows natif hors WSL, préférez
  `--listen 127.0.0.1:<port>`.)
  Chaque message y tient sur **une ligne** `NOM JSON`, par exemple `OPEN {"proto":1}` ou `SENSED {"value":3}` ;
  `SUBMIT` porte le `.pbc` en hexadécimal dans une chaîne JSON. Pas de cadrage binaire à écrire, et la conversation
  se lit à l'œil.

**Le protocole est exigé, la concurrence ne l'est pas.** En `--listen`, un serveur **séquentiel**, qui traite une
connexion après l'autre sur un seul thread, est conforme : un second client attend simplement que le premier ferme sa
connexion. En `--in`/`--out`, la question ne se pose même pas : une exécution du processus correspond à une connexion.
Servir plusieurs connexions TCP à la fois est un bonus (§6).

**Essayer son binaire avant de le rendre.** Le script `scripts/demo-exec.py` (Python 3.11 ou plus, bibliothèque
standard seule) lance votre `palestre exec` dans la forme choisie, joue le client de l'annexe K et affiche ou vérifie
ce qui revient :

```bash
# une exécution, chaque message affiché ; SENSE, ACT et RAND reçoivent des réponses fixes
python3 scripts/demo-exec.py --mode tcp  demo corpus/edge/032-act-already-acted/program.pbc
python3 scripts/demo-exec.py --mode fifo demo corpus/edge/032-act-already-acted/program.pbc

# le corpus public rejoué contre votre binaire : rappels et RESULT comparés à expected.json
python3 scripts/demo-exec.py --mode fifo --palestre target/release/palestre check corpus/
```

`--palestre` désigne votre binaire (`target/debug/palestre` par défaut), `--connect <hôte:port>` vise un
`exec --listen` déjà lancé (dans un débogueur, par exemple), `check -v` affiche chaque message. Le script est court
et commenté : c'est aussi un exemple de client complet, sous les deux formes.

Ce script est un **outil de mise au point**, pas un livrable : il ne remplace ni votre suite `cargo test` ni le script
de reproductibilité que le niveau minimal vous demande, qui restent les vôtres. Passer le corpus public ne mesure pas
grand-chose — il se rejoue à volonté ; ce sont les cas cachés qui mesurent, le jour de la soutenance.

### Niveau Minimal (MVP) pour 10/20

Le niveau minimal fonctionnel conditionnant la validation du module (**10/20**) garantit l'acquisition du socle
fondamental :

1. **Chargeur et validateur PBC robuste** :
    * Décodage et validation stricte du format binaire `PBC1` (en-tête, table des constantes, code).
    * Tolérance absolue aux pannes : rejet systématique de tout binaire tronqué ou corrompu par une erreur typée (**zéro
      `panic`**, zéro crash).
2. **Couverture de tests de l'exécution du bytecode** :
    * Moteur d'exécution validant une couverture raisonnable des instructions pivots : manipulation de pile (`CONST`,
      `PUSHI16`, `DROP`, `DUP`, `SWAP`), arithmétique et comparaisons (`ADD`, `SUB`, `MUL`, `DIV`, `EQ`, `LT`, `GT`),
      mémoire persistante (`LOADX`/`STOREX` ou `LOAD`/`STORE`), sauts (`JMP`, `JZ`, `JNZ`) et facturation déterministe
      du gaz.
    * Suite de tests automatisés (`cargo test`) démontrant de manière reproductible la conformité de ce jeu
      d'instructions.
3. **Démonstration de match entre agents `.pbc` simples** :
    * Boucle de match fonctionnelle opposant deux agents simples fournis sous forme de bytecode binaire (par exemple
      l'agent inerte `idler` et un agent mobile basique se déplaçant ou récoltant).
    * Exécution des tours avec mise à jour du plateau, décompte du gaz et application des actions élémentaires.
4. **Commandes et script de reproductibilité** :
    * Fourniture d'une commande CLI claire ou d'un court script permettant au jury de rejouer le match de démonstration
      et la suite de tests sans friction.

### Outils de développement suggérés

Pour faciliter vos tests et la mise au point de vos agents, vous comprendrez rapidement l'intérêt de disposer d'outils
d'assemblage et de désassemblage (ou plus tard d'un langage source plus élaboré).
Il vous est fortement conseillé de développer vos propres commandes d'outillage (par exemple au sein du même binaire
`palestre`) :

```bash
palestre asm agent.asm -o agent.pbc       # assemblage textuel
palestre disasm agent.pbc                  # désassemblage lisible
palestre run agent.pbc                     # exécution locale d'un agent pour test
```

La syntaxe d'un éventuel assembleur textuel est libre (mnémoniques, étiquettes, directives).
Si vous le développez, une propriété fondamentale et particulièrement robuste à vérifier par vos tests est
l'aller-retour :

```rust
asm(disasm(p)) == p   // pour tout binaire valide p
```

### Ouvertures et extensions libres : l'Arène et les Matches

La spécification normative formalise en [annexe E](SPEC-PBC-v1.md#annexe-e) le déroulement exact d'un tour
([E.2](SPEC-PBC-v1.md#e2)), le comportement des capteurs `SENSE` ([E.3](SPEC-PBC-v1.md#e3)), des actions `ACT`
([E.4](SPEC-PBC-v1.md#e4)) et les conditions d'arbitrage et de victoire ([E.5](SPEC-PBC-v1.md#e5)).

Vous êtes libres de concevoir votre propre moteur de simulation d'arène locale, permettant d'opposer deux programmes sur
une grille avec ressources et murs.
Vous pouvez également imaginer des visualiseurs (TUI ou graphiques), des tournois automatisés ou des langages de haut
niveau.
Ces développements sont vivement encouragés et valorisés dans le cadre des ouvertures et bonus (§6).

---

## 🛠 3. Contraintes Techniques

### Langage et Bibliothèques

* **Langage** : Rust, édition 2021 ou 2024.
* **Pas de `unsafe`** : `#![forbid(unsafe_code)]` sur l'ensemble de votre moteur d'exécution et de décodage. Sans
  exception.
* **Pas d'`async`** : ni `async`/`await`, ni `tokio`, ni `futures`. Ce n'est pas une préférence de style : un runtime
  asynchrone introduit un ordonnancement non maîtrisé, source de non-déterminisme. La machine est **monotâche par
  construction** :
  une boucle, un compteur ordinal, aucune concurrence au cœur de l'exécution.
* **Concurrence** : **facultative**. C'est un bonus (§6), le serveur séquentiel du §2 suffit. Si vous en écrivez,
  utilisez **`std` uniquement** (`thread::spawn`, `thread::scope`, `mpsc`, `Mutex`), et aucun verrou n'entre dans la
  boucle d'exécution. Une connexion ne porte qu'une exécution à la fois, sans pipelining ([K.4](SPEC-PBC-v1.md#k4)), et
  le résultat ne dépend que de ce que le client a envoyé ([K.5](SPEC-PBC-v1.md#k5)). Rien n'oblige donc les connexions
  à partager quoi que ce soit, pas même un compteur de sessions : un thread par connexion suffit, sans verrou — deux
  exécutions sur deux connexions ne se voient pas. Si vous partagez quelque chose, un cache de programmes par exemple,
  c'est une décision : elle va au journal.
* **Qualité exigée** :
    * Minimisation des `unwrap()`, `expect()` et `panic!()` (tolérés uniquement dans les tests unitaires). Dans le
      moteur
      d'exécution et le décodeur, ils sont **strictement interdits** : l'invariant 5 les exclut par construction.
    * **Aucune allocation** dans la boucle d'exécution d'un tour. Pile, mémoire et pile d'appels sont de taille fixe et
      bornée :
      dimensionnez vos tampons à l'avance.
* **Ce qui sort du cours sera interrogé en priorité.** Vous répondez de chaque ligne de code présente dans votre dépôt.
  Une
  construction que vous savez expliquer, motiver et modifier en direct vous rapporte des points ; une construction
  opaque
  ou adoptée aveuglément vous en coûtera — et davantage encore si elle est sophistiquée, parce qu'elle attire la
  question.
  Le choix simple que vous maîtrisez bat toujours le choix élégant que vous subissez.

* **Dépendances autorisées** (toute autre bibliothèque doit être validée préalablement) :
    * `sha2` (calculs de hachage SHA-256)
    * `thiserror` (types d'erreurs idiomatiques)
    * `clap` (parsing d'arguments en ligne de commande)
    * `serde`, `serde_json` (sérialisation des trames réseau et configurations, jamais dans la boucle interne de la VM)
    * `rand` (pour vos tests ou la génération de cartes)
    * `proptest` (tests de propriétés)
    * `criterion` (benchmarking et mesure de performance)
    * `arbitrary`, `cargo-fuzz` (fuzzing et validation de robustesse)
* **Interdits explicites** :
    * Machines virtuelles et interpréteurs tiers (`wasmi`, `wasmtime`, `rhai`, `revm`, `mlua`, etc.).
    * Générateurs de parseurs (`pest`, `nom`, `lalrpop`, `chumsky`).
      Si vous réalisez un assembleur ou compilateur, votre parseur s'écrit à la main.

### Recommandations de tests et bonnes pratiques

* Tests unitaires exhaustifs par module (décodage, cycle de gaz, instructions, fautes, trames réseau).
* **Tests de propriétés (recommandé)** : l'utilisation d'une bibliothèque comme `proptest` constitue une excellente
  pratique pour éprouver automatiquement les invariants fondamentaux :
    * Déterminisme absolu de l'exécution pour une mémoire et des entrées identiques.
    * Terminaison garantie et respect du budget de gaz sur bytecode arbitraire.
    * Atomicité du tour en cas de faute (restauration d'état conforme à [E.2](SPEC-PBC-v1.md#e2)).
    * Si vous implémentez un assembleur/désassembleur : l'aller-retour `asm(disasm(p)) == p`.
* **Fuzzing (bonne pratique)** : fuzzer le chargeur binaire et le décodeur (`cargo-fuzz` / `arbitrary`) est une pratique
  vivement encouragée pour consolider l'invariant 5 (absence totale de `panic` sur des suites d'octets hostiles,
  aléatoires ou corrompues).

---

## 🤝 4. Modalités de réalisation

* **Groupes** : 3 ou 4 personnes. Charge estimée : 30h par étudiant.
* **Git** : commits nominatifs. L'historique Git doit impérativement refléter une contribution réelle et équilibrée de
  chaque participant.
* **Interface graphique ou TUI** : facultative, valorisée en bonus.

### Calendrier et jalons indicatifs

Les jalons ci-dessous constituent des repères de progression suggérés pour organiser votre travail :

| Jalon   | Attendu                                                                                         | Vérification                                                   |
|---------|-------------------------------------------------------------------------------------------------|----------------------------------------------------------------|
| **J1**  | Dépôt configuré, CI en place, chargeur PBC, validation du binaire et décodeur d'instructions    | Tests unitaires du chargeur et du décodeur validés             |
| **J2**  | Moteur d'exécution complet : pile, arithmétique, gaz, sauts, appels, fautes typées              | Tests des instructions, du budget de gaz et des 16 fautes      |
| **J3**  | Exécuteur : implémentation des trames de l'annexe K (`--in`/`--out` ou `--listen <adresse>`)    | Sessions, exécutions et rappels `SENSE`/`ACT`/`RAND` conformes |
| **J4**  | **Journée d'interopérabilité (en salle)** : confrontation des clients et exécuteurs entre groupes | Échanges croisés de bytecode et d'exécuteurs `palestre exec` |
| **J5**  | Consolidation des tests, bonnes pratiques (propriétés, fuzzing), documentation d'architecture   | Suite de tests consolidée, documentation finalisée             |
| **Gel** | Dernier commit pris en compte la veille de la soutenance                                        | `git log`                                                      |

### Le journal de décisions (ADR) 📓

L'assistance par intelligence artificielle est **autorisée sans restriction**.
En contrepartie, vous devez impérativement tenir un journal de décisions d'architecture (ADR) versionné dans votre
dépôt.

**Pourquoi c'est la pièce maîtresse du dépôt.** Un assistant écrit du code plus vite que vous ne le lisez ; il ne décide
de rien à votre place. Le journal est l'endroit où une suggestion devient une décision : écrire le contexte, poser deux
options côte à côte et dire ce qui vous ferait changer d'avis, c'est **comprendre avant de commiter**, et c'est souvent
en l'écrivant qu'on découvre que la question était mal posée. Pour l'équipe, c'est la mémoire commune — à trois ou
quatre, avec un assistant, personne ne sait seul pourquoi le code est ce qu'il est. Pour l'évaluation, c'est **la seule
trace de votre raisonnement** : du code peut se générer, un raisonnement daté qui précède le code qu'il motive ne se
reconstitue pas. Le jury le lit, y pioche en soutenance (§5), et y adosse les bonus. Un journal tenu sérieusement est
le meilleur investissement du projet ; un journal de façade est ce qui se voit le plus vite.

* **Un fichier par décision** : dans le répertoire `journal/`, nommé par exemple `journal/D-001-structure-vm.md`.
* **En-tête** : identifiant, date, auteurs, statut (`proposée` / `adoptée` / `révisée` / `abandonnée`), commits
  concernés.
* **Cinq sections obligatoires** :
    1. **Contexte** — le problème ou la question d'architecture rencontrée ;
    2. **Options envisagées** — au moins deux alternatives crédibles, avec leurs compromis ;
    3. **Ce que l'assistant IA a proposé** — fidèlement retranscrit, y compris lorsque la suggestion était exacte ou
       erronée ;
    4. **Ce que nous avons décidé, et pourquoi** — les raisons techniques du choix retenu par l'équipe ;
    5. **Ce qui nous ferait changer d'avis** — le signal technique ou la métrique qui montrerait que le choix était
       sous-optimal.
* **Règle d'antériorité** : les décisions doivent être commitées au fil de l'eau, avant ou en même temps que le code
  associé.
  Un journal rédigé rétrospectivement en bloc dans les derniers jours ne sera pas crédible.
* **Attendu** : au moins **dix entrées**, réparties sur les composants et sur la durée du projet. La section 3 est tenue
  honnêtement : quand vous retenez la proposition de l'assistant, dites ce que vous en avez vérifié et ce qui vous a
  convaincus. Quand votre compréhension progresse — un test qui casse, une trame refusée, une discussion à J4 —
  **révisez** l'entrée (statut `révisée`) plutôt que de la réécrire : une décision qui a évolué pour de bonnes raisons
  vaut mieux qu'une décision qui n'a jamais été questionnée. Les échecs y ont leur place : une décision `révisée` ou
  `abandonnée`, avec ce qui l'a fait tomber, vaut mieux qu'un journal où tout a marché du premier coup.
* **Condition impérative pour les bonus (palier 16–20)** : Tout bonus ou ouverture revendiqué lors de l'évaluation doit
  obligatoirement faire l'objet d'un fichier ADR dédié dans `journal/D-xxx.md`.
  Cette entrée doit spécifier précisément le besoin, les options de conception étudiées, ce que l'assistant IA a
  proposé, les arbitrages retenus et les tests prouvant son bon fonctionnement.
  Aucun point au titre des bonus ne sera accordé sans cette traçabilité formelle.

---

## ⚖️ 5. Évaluation et Intelligence Artificielle

L'IA est un outil d'assistance, pas un remplaçant.
Aucune règle purement formelle ne peut empêcher un modèle de générer du code : le seul filtre souverain et irréfutable
est le clavier, sans réseau, devant le jury lors de la soutenance.

### Critères d'évaluation

Le projet est évalué selon cinq dimensions complémentaires :

1. **Architecture et Conception** :
    * Clarté et modularité de la conception, séparation nette entre le format PBC (`pbc`), le moteur d'exécution et la
      couche protocole (`exec`).
    * API publique claire, cohérente et restreinte.
    * Modélisation rigoureuse des états et des erreurs (typage fort) : les états invalides sont inreprésentables.
    * Extensibilité maîtrisée : utilisation judicieuse des traits et de la généricité en Rust.

2. **Conformité et Déterminisme** :
    * Validation stricte du format binaire PBC et respect scrupuleux de la spécification `SPEC-PBC-v1.md` (jeu
      d'instructions [B.3](SPEC-PBC-v1.md#b3), cycle de gaz [B.2](SPEC-PBC-v1.md#b2), liste fermée des 16
      fautes [B.5](SPEC-PBC-v1.md#b5)).
    * Interopérabilité : conformité complète au protocole de l'[annexe K](SPEC-PBC-v1.md#annexe-k) via
      `palestre exec --listen <adresse>` ou `palestre exec --in <chemin> --out <chemin>`.
    * Matrice croisée lors de la soutenance : test de vos programmes sur les exécuteurs des autres groupes et de la
      référence.
    * Respect absolu des six invariants fondamentaux (*déterminisme, terminaison, atomicité, isolation, absence de
      `panic`, coût annoncé*).


3. **Qualité Rust et Démarche de Test** :
    * Code idiomatique respectant les conventions Rust : gestion exhaustive des erreurs via `Result`/`Option`.
    * Absence totale de `panic!`, `unwrap()`, `unsafe` et d'`async`.
    * Robustesse éprouvée par les tests : tests unitaires, démarche de tests de propriétés (`proptest`) et fuzzing du
      chargeur binaire.

    * Respect strict des linters officiels : `cargo clippy -- -D warnings` et `cargo fmt` impeccables.

4. **Traçabilité et Démarche d'Ingénierie** :
    * Rigueur du journal de bord architectural (ADR) dans `journal/` illustrant une progression chronologique continue
      et documentée.
    * Recul critique documenté face aux propositions des assistants IA.
    * Historique Git équilibré témoignant de la contribution réelle et mesurable de chaque membre du groupe.

5. **Maîtrise en Soutenance et Live-Coding** :
    * Clarté de la démonstration et aisance de navigation dans le code source sans réseau.
    * Réactivité et lucidité lors des épreuves de modification en direct au clavier (MOB programming).
    * Capacité individuelle à expliquer, justifier et modifier n'importe quelle portion du projet.

### Barème

L'évaluation s'articule autour des cinq paliers :

* **16 à 20** : **Objectifs dépassés** — Qualité de conception exceptionnelle, robustesse sans faille démontrée par
  fuzzing, et bonus ambitieux pleinement opérationnels, préalablement spécifiés et minutieusement documentés dans le
  journal d'architecture (ADR).
* **13 à 15** : **Ensemble des objectifs atteints** — Implémentation complète et rigoureusement conforme aux
  spécifications (chargeur, machine, exécuteur [annexe K](SPEC-PBC-v1.md#annexe-k) en `--in`/`--out` ou `--listen`),
  couverture de tests solide, journal d'architecture complet et soutenance fluide démontrant une excellente maîtrise
  technique.
* **10 à 12** : **Objectifs globalement atteints avec des écarts mineurs** — Niveau minimal (MVP) atteint : chargeur PBC
  sans crash, exécution fonctionnelle d'un match entre agents simples et couverture raisonnable du jeu d'instructions
  par des tests automatisés.
* **5 à 9** : **Écarts majeurs par rapport aux objectifs** — Niveau minimal incomplet ou instable, gestion des erreurs
  défaillante, couverture de tests lacunaire, journal ADR superficiel ou difficultés significatives lors des épreuves
  pratiques en soutenance.
* **0 à 4** : **Écarts critiques par rapport aux objectifs** — Non-compilation du projet, présence d'`unsafe`, d'`async`
  ou de `panic!`, violations répétées des invariants fondamentaux, ou projet produit par IA sans compréhension prouvée.

### Niveau minimal (MVP) pour 10/20

Le niveau minimal fonctionnel conditionnant la validation du module (**palier 10 à 12**) est rigoureusement
contractualisé :

* **Chargeur PBC robuste** : validation stricte du format binaire `PBC1`, rejet propre des entrées corrompues,
  incomplètes ou tronquées sans aucun crash (**zéro `panic`**).
* **Couverture de tests de l'exécution du bytecode** : suite de tests automatisés (`cargo test`) couvrant de manière
  vérifiable les instructions pivots du jeu PBC (manipulation de la pile `CONST`/`PUSHI16`/`DROP`, arithmétique,
  comparaisons, mémoire persistante `LOADX`/`STOREX` ou `LOAD`/`STORE`, sauts `JMP`/`JZ`/`JNZ` et gestion déterministe
  du gaz).
* **Démonstration d'un match d'agents simples** : simulation fonctionnelle opposant deux agents `.pbc` élémentaires (ex:
  `idler`, agent de déplacement ou de récolte simple), attestant du bon déroulement des tours, de la mise à jour de
  l'état du monde et de la terminaison.
* **Reproductibilité immédiate** : commandes CLI directes ou court script automatisé facilitant la reproduction directe
  du match et de la suite de tests par le jury.

### La soutenance orale : régulateur et malus

Le code livré et gelé fixe un plafond théorique de notation. **La soutenance orale n'est pas une simple addition de
points supplémentaires : elle constitue un instrument de validation et de régulation (malus).**

Une excellente prestation orale confirme le niveau du livrable.
En revanche, toute défaillance constatée en direct (hésitations prolongées, incapacité à retrouver l'origine d'une
structure, échec lors des modifications demandées) entraîne l'application d'un **malus direct et substantiel** dégradant
la note finale.

#### Clause de sanction IA : dégradation jusqu'à 0/20

L'intelligence artificielle est un assistant de productivité, non un auteur de substitution. **Tout écart significatif
entre le niveau technique du code présenté et l'incapacité individuelle ou collective à le défendre, l'expliquer ou le
modifier en direct au clavier sans réseau entraînera une dégradation drastique de la note, pouvant descendre jusqu'à
0/20 s'il est avéré que le projet a été produit par IA sans action ni compréhension réelles des étudiants.**

### Les épreuves pratiques : Le chapeau 🎩

La soutenance s'articule autour de deux *chapeaux* et d'épreuves concrètes au clavier :

* **Le jury pioche dans votre journal (ADR)** : Une décision d'architecture est tirée au sort.
  Vous devez la résumer sans notes, montrer le code qui l'implémente, expliquer l'alternative écartée (voire en
  implémenter le début), et justifier l'antériorité de la décision dans `git log`.
* **Le récit de ce qui n'a pas marché** : pour la décision tirée, chaque membre du groupe est invité à raconter ce qui
  n'a pas marché — le bug qui a coûté une soirée, l'option abandonnée et pourquoi, la proposition de l'assistant qui
  était fausse et comment vous l'avez détectée, la divergence trouvée à J4.
  Un récit d'échec précis, que le dépôt corrobore (commit, entrée de journal `révisée` ou `abandonnée`), est une preuve
  d'activité qu'ni l'assistant ni un coéquipier ne peut fournir à votre place.
  Un groupe qui n'a rien à raconter n'a pas rencontré la spécification.
* **Vous piochez dans un chapeau de questions de code** : Questions techniques transversales, communes à toutes les
  implémentations et conçues sur la base de la spécification :
    * **Navigation (sans assistance IA)** : localiser où est appliqué un invariant, expliquer la transition d'un opcode,
      justifier un type d'erreur ou la durée de vie d'une référence (`&mut`). **L'incapacité à naviguer dans son propre
      code est éliminatoire.**
    * **Conformité & cas limites** : diagnostiquer et faire passer un cas de test inédit ou une trame malformée.
    * **Spécification v2** : ajout d'une instruction ou modification d'une règle de gaz ; analyse des tests impactés.
    * **Interopérabilité** : identification d'un cas de divergence face à un bytecode ou un serveur tiers.
    * **Protocole & Concurrence** : traitement des coupures de flux (EOF / coupure réseau) et des trames malformées ; si
      vous avez écrit un serveur concurrent, justification rigoureuse des primitives de synchronisation standard (`Arc`,
      `Mutex`, `RwLock`, `mpsc`).

#### Format des modifications en direct : MOB programming

L'épreuve collective de modification s'effectue en direct sous format **MOB programming** :

* **Un seul clavier pour l'équipe**, pendant que les autres membres guident et conçoivent la solution.
* À la fin du temps imparti, la suite de tests (`cargo test`) doit être au vert (ou bien avancer dans la bonne
  direction, sur appréciation du jury).
* L'évaluation porte autant sur la méthode que sur le résultat : temps de localisation, pertinence du guidage collectif
  et surtout **réaction lucide face aux erreurs du compilateur Rust** (comprendre un message du borrow checker plutôt
  que tenter des `clone()` au hasard).

### La séance d'interopérabilité — jalon J4, lors de la séance de décembre

Organisée en séance collective en décembre, elle permet de confronter vos implémentations en direct : tests de vos
binaires PBC sur les machines des camarades, vérification des échanges via `palestre exec` (`--listen` ou
`--in`/`--out`).
Aucun point n'est attribué ce jour-là : c'est une occasion privilégiée de détecter les divergences de consensus et
d'enrichir votre journal de décisions.

Un groupe en retard n'est pas pénalisé — il vient avec ce qu'il a, et même un chargeur seul se compare utilement.
Ce que vous en tirez, vous le ramenez dans votre journal : c'est là qu'il vous rapportera.

---

## 🎁 6. Bonus dont certains ambitieux

Pour dépasser les objectifs (palier 16 à 20 du barème) :

> **Règle impérative d'éligibilité des bonus** :  
> Aucun bonus ne sera valorisé au titre du palier 16–20 s'il n'est pas **précisément spécifié, implémenté avec rigueur
et intégralement documenté dans un fichier ADR dédié (`journal/D-xxx.md`)**.  
> Ce document doit expliciter le problème technique résolu, les options architecturales envisagées, le recul critique
> face aux propositions de l'IA et la stratégie de tests automatisés associée. Tout bonus non documenté dans l'ADR ou non
> maîtrisé lors du live-coding en soutenance sera ignoré.

* **Assembleur et désassembleur textuels** : outillage de développement complet (compilation d'une syntaxe textuelle
  libre vers `.pbc`, désassemblage lisible, test de propriété `asm(disasm(p)) == p`).
* **Arène complète et simulation de tournois** : implémentation intégrale de l'[annexe E](SPEC-PBC-v1.md#annexe-e)
  (monde, grille, tours, arbitrage), permettant de simuler des matches multi-agents et d'organiser des compétitions de
  stratégie en local.
* **Serveur concurrent** : servir plusieurs connexions de l'Annexe K à la fois, en `std` seul, sans aucun état partagé
  entre connexions.
  Un client lent, ou tué en cours d'écriture, ne doit gêner personne.
  Le bonus se prouve par un test : **les transcripts de rappels et les `RESULT` doivent être identiques octet pour octet
  à ceux du serveur séquentiel.**

  Préparez-vous à dire quel type traverse chez vous une frontière de thread, et pourquoi il le peut.

* **Vérificateur statique de bytecode** : analyse statique préalable du bytecode garantissant *avant toute exécution*
  qu'aucun saut n'atterrit hors des limites ou sur une cible invalide, et bornant la hauteur maximale de pile (analogue
  aux vérificateurs WASM/EVM).
  L'absence de marqueur de saut dans `PBC v1` rend le problème réellement intéressant : c'est exactement pour cette
  raison que l'EVM a introduit `JUMPDEST` et que WASM a renoncé au saut libre.
  Le bonus le plus riche du lot, et celui qui prépare le mieux le cours de WebAssembly.
* **Fuzzing différentiel** : test automatisé confrontant votre exécuteur à celui d'un autre groupe pour détecter les cas
  de divergences subtiles.
* **Langage source de haut niveau** : conception d'un compilateur pour un langage source dédié (avec variables, boucles,
  fonctions), compilant vers le bytecode PBC, écrit entièrement à la main sans générateur de parseur.

  **La syntaxe est la vôtre**, et c'est le bonus qui laisse la plus grande liberté de conception.

* **Optimisations du compilateur** — suppose le bonus précédent.
  Propagation de constantes, *peephole*, élimination de code mort, avec preuve d'équivalence par test différentiel
  contre la version non optimisée.
* **Optimisation de la machine** — *threaded dispatch*, super-instructions, et **mesure** du gain réel, y compris quand
  il est négatif.
* **Optimisations de la VM** : mise en œuvre de techniques avancées de machine virtuelle (*threaded code dispatch*,
  super-instructions) avec benchmarks rigoureux sous `criterion`.
* **Rejeu visuel (TUI ou Web/WASM)** : interface visuelle animant le déroulement d'une partie ou l'état de la machine
  tour par tour (en consommant passivement les données d'exécution sans recalculer les règles). **Le médium est
  libre** : TUI (`ratatui`), fenêtre native (`egui`, `macroquad`), sortie statique (SVG, PNG, page HTML/CSS), export
  d'animation, ou rendu dans le navigateur via votre build WebAssembly.
  La bibliothèque que cela suppose est à faire valider, comme toute dépendance hors de la liste du §3 — et la règle «
  pas de JavaScript ni TypeScript » ne souffre pas d'exception : une page web se pilote en Rust compilé vers WASM, pas
  en script.

  Attention : c'est ce qu'un assistant produit le mieux et le plus vite ; c'est donc un bonus modeste, et vous serez
  interrogés dessus comme sur le reste, en particulier sur les décisions d'architecture associées.

* **Cible `no_std` et portage WebAssembly** : rendre votre moteur d'exécution compilable en environnement embarqué sans
  `std` (`alloc` seul), ou exécutable dans un navigateur web via WebAssembly.

---
*Affûtez votre code et rendez-vous à la palestre !* 🏛️⚙️
