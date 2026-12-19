//! Le harnais de corpus : chaque cas est exécuté sur la machine puis comparé à son `expected.json`
//! (`corpus/FORMAT.md`, « Rejouer un cas » ; `journal/D-009`, option C).
//!
//! Un faux environnement ([`ScriptedEnv`]) répond aux rappels `SENSE`, `ACT` et `RAND` avec les
//! réponses du `case.toml`, et vérifie à chaque rappel que la question posée est celle du
//! transcript. La comparaison suit l'ordre de K.5 et s'arrête à la première différence :
//! rappels → `gas_used` → `fault` → `act` → `trace` → `mem`. Un gaz faux explique presque toujours
//! une mémoire fausse, jamais l'inverse : on corrige le premier champ en erreur d'abord.

mod common;

use std::num::NonZeroU16;

use common::case_dirs;
use palestre::corpus::{Answer, Case, Exec, Expected, ExpectedCall, ExpectedExec};
use palestre::fault::Fault;
use palestre::pbc::Program;
use palestre::vm::{Env, Machine};
use palestre::SPEC_VERSION;

/// Les noms d'action de E.4, indexés par le numéro `k` de `ACT k`.
const ACTION_NAMES: [&str; 4] = ["MOVE", "TAKE", "DROP", "EAT"];

fn action_name(kind: u8) -> &'static str {
    ACTION_NAMES
        .get(usize::from(kind))
        .copied()
        .unwrap_or("inconnue")
}

/// Rejoue le transcript : le n-ième rappel de la machine reçoit la n-ième réponse du cas, à
/// condition que la question soit celle que `expected.json` annonce. Sinon, l'erreur technique
/// (`String`) interrompt le tour : c'est une divergence de **rappels**, jamais une faute.
struct ScriptedEnv<'a> {
    calls: &'a [ExpectedCall],
    answers: &'a [Answer],
    /// Nombre de rappels déjà posés par la machine.
    posed: usize,
}

impl ScriptedEnv<'_> {
    /// Le rappel suivant du transcript et sa réponse, ou une erreur si la machine en pose un de trop.
    fn next(&mut self, asked: &str) -> Result<(ExpectedCall, Answer), String> {
        let index = self.posed;
        self.posed += 1;
        match (self.calls.get(index), self.answers.get(index)) {
            (Some(call), Some(answer)) => Ok((call.clone(), *answer)),
            _ => Err(format!(
                "rappels : la machine pose un rappel de trop (n°{}) : {asked}",
                index + 1
            )),
        }
    }

    fn mismatch(&self, asked: &str, wanted: &ExpectedCall) -> String {
        format!(
            "rappels : n°{}, la machine pose {asked}, le transcript attend {wanted:?}",
            self.posed
        )
    }
}

impl Env for ScriptedEnv<'_> {
    type Error = String;

    fn sense(&mut self, sensor: u8) -> Result<Result<i64, Fault>, String> {
        let asked = format!("SENSE {sensor}");
        let (call, answer) = self.next(&asked)?;
        match (&call, answer) {
            (ExpectedCall::Sense { k, .. }, Answer::Sense(value)) if *k == sensor => Ok(Ok(value)),
            (ExpectedCall::Sense { k, .. }, Answer::SenseFault(fault)) if *k == sensor => {
                Ok(Err(fault))
            }
            _ => Err(self.mismatch(&asked, &call)),
        }
    }

    fn act(&mut self, kind: u8, arg: i64) -> Result<bool, String> {
        let asked = format!("ACT {} (k = {kind}) arg = {arg}", action_name(kind));
        let (call, answer) = self.next(&asked)?;
        match (&call, answer) {
            (
                ExpectedCall::Act {
                    kind: wanted_kind,
                    arg: wanted_arg,
                    ..
                },
                Answer::Act(ok),
            ) if wanted_kind == action_name(kind) && *wanted_arg == arg => Ok(ok),
            _ => Err(self.mismatch(&asked, &call)),
        }
    }

    fn rand(&mut self) -> Result<i64, String> {
        let (call, answer) = self.next("RAND")?;
        match (&call, answer) {
            (ExpectedCall::Rand { .. }, Answer::Rand(value)) => Ok(value),
            _ => Err(self.mismatch("RAND", &call)),
        }
    }
}

/// Exécute une exécution du cas et la compare à son attendu. `Err` nomme le **premier** champ
/// divergent, dans l'ordre : rappels, `gas_used`, `fault`, `act`, `trace`, `mem`.
fn replay(program: &Program, exec: &Exec, expected: &ExpectedExec) -> Result<(), String> {
    let budget = NonZeroU16::new(exec.budget).ok_or("budget nul dans le case.toml")?;
    let mut env = ScriptedEnv {
        calls: &expected.calls,
        answers: &exec.answers,
        posed: 0,
    };
    let mut machine = Machine::new(exec.mem);
    let result = machine.run(program, budget, &mut env)?;

    // 1. Rappels : tous ceux du transcript doivent avoir été posés (les trop posés ont échoué plus haut).
    if env.posed != expected.calls.len() {
        return Err(format!(
            "rappels : {} posés, {} attendus",
            env.posed,
            expected.calls.len()
        ));
    }
    let want = &expected.result;
    // 2. Gaz.
    if result.gas_used != want.gas_used {
        return Err(format!(
            "gas_used : obtenu {}, attendu {}",
            result.gas_used, want.gas_used
        ));
    }
    // 3. Faute.
    if result.fault != want.fault {
        return Err(format!(
            "fault : obtenu {:?}, attendu {:?}",
            result.fault, want.fault
        ));
    }
    // 4. Action tentée, même échouée.
    let got_act = result
        .action
        .map(|a| (action_name(a.kind).to_string(), a.arg, a.ok));
    let want_act = want.act.as_ref().map(|a| (a.kind.clone(), a.arg, a.ok));
    if got_act != want_act {
        return Err(format!("act : obtenu {got_act:?}, attendu {want_act:?}"));
    }
    // 5. Trace.
    if result.trace != want.trace.as_slice() {
        return Err(format!(
            "trace : obtenu {:?}, attendu {:?}",
            result.trace, want.trace
        ));
    }
    // 6. Mémoire : la première cellule qui diffère.
    if want.mem.len() != result.memory.len() {
        return Err(format!(
            "mem : {} cellules attendues, la machine en a {}",
            want.mem.len(),
            result.memory.len()
        ));
    }
    if let Some((cell, (got, wanted))) = result
        .memory
        .iter()
        .zip(&want.mem)
        .enumerate()
        .find(|(_, (got, wanted))| got != wanted)
    {
        return Err(format!("mem[{cell}] : obtenu {got}, attendu {wanted}"));
    }
    Ok(())
}

/// Rejoue un répertoire de cas entier ; `Err` porte le premier écart, avec la clause à relire.
fn run_case(dir: &std::path::Path) -> Result<(), String> {
    let case = Case::load(&dir.join("case.toml")).map_err(|e| e.to_string())?;
    let bytes = std::fs::read(dir.join("program.pbc")).map_err(|e| e.to_string())?;
    let loaded = Program::load(&bytes);
    let clause = format!("clause {}", case.clause);

    // Refus de chargement (A.2) : pas d'`expected.json`, pas d'exécution.
    if let Some(fault) = case.load_error {
        return match loaded {
            Err(got) if got == fault => Ok(()),
            other => Err(format!(
                "chargement : refus {fault:?} attendu, obtenu {:?} ({clause})",
                other.map(|_| "programme accepté")
            )),
        };
    }

    let program = loaded.map_err(|e| format!("chargement : refusé ({e}) ({clause})"))?;
    let expected = Expected::load(&dir.join("expected.json")).map_err(|e| e.to_string())?;

    // Une comparaison n'a de sens qu'à MAJEUR.MINEUR égaux (H.1).
    let major_minor = |v: &str| v.split('.').take(2).collect::<Vec<_>>().join(".");
    if major_minor(&expected.spec_version) != major_minor(SPEC_VERSION) {
        return Err(format!(
            "spec_version : le corpus dit {}, le code implémente {SPEC_VERSION}",
            expected.spec_version
        ));
    }
    if expected.executions.len() != case.execs.len() {
        return Err(format!(
            "{} exécutions dans case.toml, {} dans expected.json",
            case.execs.len(),
            expected.executions.len()
        ));
    }
    for (i, (exec, want)) in case.execs.iter().zip(&expected.executions).enumerate() {
        replay(&program, exec, want).map_err(|e| format!("exécution {i} : {e} ({clause})"))?;
    }
    Ok(())
}

#[test]
fn every_corpus_case_replays_as_expected_json_says() {
    let dirs = case_dirs();
    assert_eq!(dirs.len(), 65, "le corpus public compte 65 cas");

    let failures: Vec<String> = dirs
        .iter()
        .filter_map(|dir| {
            let name = dir.file_name()?.to_string_lossy().into_owned();
            run_case(dir).err().map(|e| format!("  {name} : {e}"))
        })
        .collect();

    assert!(
        failures.is_empty(),
        "{} cas sur {} divergent :\n{}",
        failures.len(),
        dirs.len(),
        failures.join("\n")
    );
}

/// Le harnais n'est pas vide de sens : une attente faussée doit être vue, sur le bon champ.
#[test]
fn the_harness_notices_a_wrong_expectation_on_the_right_field() {
    let dir = case_dirs()
        .into_iter()
        .find(|d| d.join("expected.json").exists())
        .unwrap();
    let case = Case::load(&dir.join("case.toml")).unwrap();
    let program = Program::load(&std::fs::read(dir.join("program.pbc")).unwrap()).unwrap();
    let expected = Expected::load(&dir.join("expected.json")).unwrap();
    let exec = &case.execs[0];
    let good = &expected.executions[0];
    assert_eq!(replay(&program, exec, good), Ok(()));

    let mut bad = good.clone();
    bad.result.gas_used = bad.result.gas_used.wrapping_add(1);
    assert!(replay(&program, exec, &bad)
        .unwrap_err()
        .starts_with("gas_used"));

    let mut bad = good.clone();
    bad.result.trace.push(12345);
    assert!(replay(&program, exec, &bad)
        .unwrap_err()
        .starts_with("trace"));

    let mut bad = good.clone();
    bad.result.mem[255] = bad.result.mem[255].wrapping_add(1);
    assert!(replay(&program, exec, &bad)
        .unwrap_err()
        .starts_with("mem[255]"));
}
