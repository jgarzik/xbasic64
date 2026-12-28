//! Deterministic fuzzing, grammar-based differential tests (AOT vs JIT vs
//! `--unsafe`), and runtime stress tests.

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use std::fs;
use std::process::Command;
use tempfile::TempDir;

use crate::common::{
    compile_and_run, compile_and_run_flags, compile_and_run_raw, compile_and_run_with_files, lines,
    run_jit,
};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, n: usize) -> usize {
        (self.next() as usize) % n
    }

    fn i32_in(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.range((hi - lo + 1) as usize) as i32
    }
}

/// Compile raw bytes with `xbasic64 -S` and verify the compiler either accepts
/// (exit 0) or cleanly rejects (exit 1) -- never panics (101) or aborts.
fn assert_compiler_never_panics(tmp: &TempDir, name: &str, bytes: &[u8]) {
    let bas = tmp.path().join(name);
    let out = tmp.path().join(format!("{name}.out"));
    fs::write(&bas, bytes).expect("write fuzz input");

    let res = Command::new(env!("CARGO_BIN_EXE_xbasic64"))
        .arg("-S")
        .arg(&bas)
        .arg("-o")
        .arg(&out)
        .output()
        .expect("run xbasic64");

    let code = res.status.code();
    assert!(
        code == Some(0) || code == Some(1),
        "compiler crashed on {name}: exit={code:?}, stderr={}",
        String::from_utf8_lossy(&res.stderr)
    );
}

/// Arbitrary bytes (invalid UTF-8, NULs, control chars, deep nesting, extreme
/// literals) and byte-mutated real BASIC programs must never crash the
/// compiler front-end or codegen.
#[test]
fn test_fuzz_arbitrary_bytes_and_mutated_basic_never_panic() {
    let tmp = TempDir::new().unwrap();
    let mut rng = Rng::new(0x1234_5678_9abc_def0);

    // 1. Pathological handcrafted edge cases.
    let deep_parens = format!("X = {}1{}\n", "(".repeat(250), ")".repeat(250)).into_bytes();
    let deep_if = format!(
        "{}PRINT 1\n{}",
        "IF 1 THEN\n".repeat(120),
        "END IF\n".repeat(120)
    )
    .into_bytes();
    let deep_elseif = format!(
        "IF 0 THEN\nPRINT 0\n{}END IF\n",
        "ELSEIF 1 THEN\nPRINT 1\n".repeat(400)
    )
    .into_bytes();
    let long_line = format!("PRINT \"{}\"\n", "A".repeat(16384)).into_bytes();
    let long_ident = format!("{} = 1\n", "X".repeat(8192)).into_bytes();
    let edge_cases: &[(&str, &[u8])] = &[
        ("empty.bas", b""),
        ("nul_only.bas", b"\0\0\0\nPRINT 1\0\n"),
        ("invalid_utf8.bas", b"PRINT \"\xff\xfe\xfd\"\n"),
        ("unterminated_str.bas", b"PRINT \"hello\r\n"),
        (
            "extreme_nums.bas",
            b"A = 1E999999999999\nB = &HFFFFFFFFFFFFFFFFF\nC = 9999999999999999999999999999%\n",
        ),
        ("deep_parens.bas", &deep_parens),
        ("deep_if.bas", &deep_if),
        ("deep_elseif.bas", &deep_elseif),
        ("long_line.bas", &long_line),
        ("long_ident.bas", &long_ident),
    ];
    for (name, bytes) in edge_cases {
        assert_compiler_never_panics(&tmp, name, bytes);
    }

    // 2. Arbitrary raw byte streams.
    for i in 0..20 {
        let len = 1 + rng.range(256);
        let mut buf = Vec::with_capacity(len);
        for _ in 0..len {
            buf.push((rng.next() & 0xFF) as u8);
        }
        assert_compiler_never_panics(&tmp, &format!("raw_{i}.bas"), &buf);
    }

    // 3. Mutated valid BASIC programs (byte flips, insertions, truncations,
    // line swaps) so the parser gets past the first token into sema & codegen.
    let seed_program = b"\
TYPE Rec
  K AS INTEGER
  S AS STRING * 8
END TYPE
DIM R AS Rec
DIM A(5) AS LONG
CONST LIMIT = 4
SUB Bump(X%, Y$)
  X% = X% + 1
  Y$ = LEFT$(Y$ + \"!\", 6)
END SUB
FUNCTION Mix&(BYVAL N&)
  IF N& <= 1 THEN
    Mix& = 1
  ELSE
    Mix& = N& + Mix&(N& - 1)
  END IF
END FUNCTION
FOR I = 1 TO LIMIT
  A(I) = Mix&(I)
  R.K = I
  R.S = STR$(A(I))
  Bump R.K, T$
  PRINT R.K; R.S; T$
NEXT I
";
    for i in 0..30 {
        let mut mutated = seed_program.to_vec();
        let edits = 1 + rng.range(6);
        for _ in 0..edits {
            if mutated.is_empty() {
                break;
            }
            match rng.range(4) {
                0 => {
                    let pos = rng.range(mutated.len());
                    mutated[pos] = (rng.next() & 0x7F) as u8;
                }
                1 => {
                    let pos = rng.range(mutated.len());
                    mutated.remove(pos);
                }
                2 => {
                    let pos = rng.range(mutated.len());
                    let tokens: &[&[u8]] = &[
                        b" THEN ",
                        b" ELSE ",
                        b" END ",
                        b" DIM ",
                        b" AS ",
                        b"(",
                        b")",
                        b",",
                        b":",
                        b"\n",
                        b"\"",
                        b"#1",
                        b"CLEAR",
                        b"SEEK",
                        b"GO TO 10",
                    ];
                    let ins = tokens[rng.range(tokens.len())];
                    mutated.splice(pos..pos, ins.iter().copied());
                }
                _ => {
                    let cut = 1 + rng.range(mutated.len());
                    mutated.truncate(cut);
                }
            }
        }
        assert_compiler_never_panics(&tmp, &format!("mut_{i}.bas"), &mutated);
    }
}

/// Generate a deterministic, valid BASIC program exercising arithmetic,
/// strings, control flow, arrays, records, and procedures.
fn generate_program(seed: u64) -> String {
    let mut rng = Rng::new(seed);
    let mut src = String::new();

    src.push_str("TYPE Pair\n  A AS LONG\n  B AS STRING * 6\nEND TYPE\n");
    src.push_str("DIM P(4) AS Pair\n");
    src.push_str("DIM Arr&(5)\n");
    src.push_str(
        "FUNCTION StepVal&(BYVAL X&, BYVAL Y&)\n\
         IF Y& = 0 THEN\n\
           StepVal& = X&\n\
         ELSE\n\
           StepVal& = (X& * 3 + Y&) MOD 997\n\
         END IF\n\
         END FUNCTION\n",
    );
    src.push_str(
        "SUB MixStr(S$, BYVAL K%)\n\
         S$ = UCASE$(LEFT$(S$ + LTRIM$(STR$(K%)), 12))\n\
         END SUB\n",
    );

    // Seed variables with deterministic values.
    let a0 = rng.i32_in(-50, 50);
    let b0 = rng.i32_in(1, 50);
    let c0 = rng.i32_in(-20, 20);
    src.push_str(&format!(
        "A& = {a0}\nB& = {b0}\nC# = {c0}.5\nS$ = \"seed\"\n"
    ));

    // Emit a sequence of varied, guaranteed-safe statements.
    for step in 0..8 {
        match rng.range(6) {
            0 => {
                let k = rng.i32_in(1, 13);
                let ops = ["+", "-", "*"];
                let op = ops[rng.range(ops.len())];
                src.push_str(&format!(
                    "A& = (A& {op} {k}) MOD 10000\n\
                     C# = C# + (A& \\ {d}) + (B& / {d})\n",
                    d = rng.i32_in(1, 7)
                ));
            }
            1 => {
                let n = rng.i32_in(1, 6);
                let tag = ["ab", "Cd", "XyZ", "9k"][rng.range(4)];
                src.push_str(&format!(
                    "S$ = S$ + \"{tag}\"\n\
                     MixStr S$, {n}\n\
                     PRINT LEN(S$); LEFT$(S$, 4); RIGHT$(S$, 3)\n"
                ));
            }
            2 => {
                let hi = rng.i32_in(2, 5);
                src.push_str(&format!(
                    "FOR I% = 0 TO {hi}\n\
                       Arr&(I%) = StepVal&(A& + I%, B& + {step})\n\
                       A& = (A& + Arr&(I%)) MOD 5000\n\
                     NEXT I%\n"
                ));
            }
            3 => {
                let lim = rng.i32_in(2, 5);
                src.push_str(&format!(
                    "W% = 0\n\
                     WHILE W% < 10\n\
                       W% = W% + 1\n\
                       B& = (B& + W% * 2) MOD 4000\n\
                       IF W% = {lim} THEN EXIT WHILE\n\
                     WEND\n"
                ));
            }
            4 => {
                let t1 = rng.i32_in(-10, 10);
                let t2 = t1 + rng.i32_in(1, 15);
                src.push_str(&format!(
                    "SELECT CASE A& MOD 25\n\
                       CASE IS < {t1}: B& = B& + 3\n\
                       CASE {t1} TO {t2}: B& = B& + 7\n\
                       CASE ELSE: B& = B& + 11\n\
                     END SELECT\n"
                ));
            }
            _ => {
                let idx = rng.range(5);
                let other = (idx + 1) % 5;
                src.push_str(&format!(
                    "P({idx}).A = A& + {step}\n\
                     P({idx}).B = S$\n\
                     P({other}) = P({idx})\n\
                     SWAP A&, B&\n\
                     PRINT P({other}).A; P({other}).B\n"
                ));
            }
        }
    }

    src.push_str("REDIM PRESERVE Arr&(7)\n");
    src.push_str("Arr&(6) = A& + B&\n");
    src.push_str("PRINT A&; B&; INT(C#); Arr&(0); Arr&(6); S$\n");
    src
}

/// Differential test: grammar-generated valid BASIC programs must produce
/// identical stdout under AOT (safe), JIT (`xbasic64 run`), and AOT `--unsafe`.
#[test]
fn test_differential_grammar_generated_programs() {
    for i in 0..10u64 {
        let src = generate_program(0xCAFE_BABE_0000_0001 + i * 7919);

        let aot = compile_and_run_raw(&src, "").expect("AOT compile");
        aot.assert_ran_to_completion(&format!("AOT program {i}"));

        let jit = run_jit(&src, "", &[]).expect("JIT run");
        jit.assert_ran_to_completion(&format!("JIT program {i}"));

        let unsf = compile_and_run_flags(&src, "", &["--unsafe"]).expect("--unsafe compile");
        unsf.assert_ran_to_completion(&format!("--unsafe program {i}"));

        let aot_norm = aot.stdout.replace("\r\n", "\n");
        let jit_norm = jit.stdout.replace("\r\n", "\n");
        let unsf_norm = unsf.stdout.replace("\r\n", "\n");
        assert_eq!(
            aot_norm, jit_norm,
            "AOT vs JIT mismatch on seed {i}:\n{src}"
        );
        assert_eq!(
            aot_norm, unsf_norm,
            "safe vs --unsafe mismatch on seed {i}:\n{src}"
        );
    }
}

/// Stress test: open all 15 simultaneous file slots (#1..#15) mixing
/// sequential, RANDOM+FIELD+LOCK, and BINARY+SEEK I/O, verify FREEFILE raises
/// Too many files (67) when full, verify all data round-trips, and clean up.
#[test]
fn test_stress_fifteen_concurrent_files_and_locking() {
    let src = r#"
TYPE BinRec
  Id AS INTEGER
  Tag AS STRING * 6
END TYPE

DIM Slots(15) AS INTEGER
' Open slots 1..5 sequential OUTPUT, 6..10 RANDOM, 11..15 BINARY.
FOR I = 1 TO 15
  F = FREEFILE
  Slots(I) = F
  FN$ = "slot_" + LTRIM$(STR$(I)) + ".dat"
  IF I <= 5 THEN
    OPEN FN$ FOR OUTPUT AS #F
    PRINT #F, "seq"; I; I * I
  ELSEIF I <= 10 THEN
    OPEN FN$ FOR RANDOM AS #F LEN = 16
    FIELD #F, 16 AS Buf$
    LSET Buf$ = "rnd" + LTRIM$(STR$(I))
    LOCK #F, 1
    PUT #F, 1
    UNLOCK #F, 1
  ELSE
    DIM R AS BinRec
    R.Id = I * 10
    R.Tag = "bin" + LTRIM$(STR$(I))
    OPEN FN$ FOR BINARY AS #F
    PUT #F, 1, R
  END IF
NEXT I

ON ERROR GOTO FullTrap
FullErr = 0
Dummy = FREEFILE
ON ERROR GOTO 0
PRINT "FULL_ERR"; FullErr

' Verify RANDOM and BINARY handles while all 15 remain open.
OK = 0
FOR I = 6 TO 10
  F = Slots(I)
  FIELD #F, 16 AS Check$
  GET #F, 1
  IF RTRIM$(Check$) = "rnd" + LTRIM$(STR$(I)) THEN OK = OK + 1
NEXT I
FOR I = 11 TO 15
  F = Slots(I)
  DIM R2 AS BinRec
  SEEK #F, 1
  GET #F, , R2
  IF R2.Id = I * 10 AND RTRIM$(R2.Tag) = "bin" + LTRIM$(STR$(I)) THEN OK = OK + 1
NEXT I

CLOSE
PRINT "AFTER_CLOSE"; FREEFILE

' Reopen sequential files 1..5 and verify contents.
FOR I = 1 TO 5
  FN$ = "slot_" + LTRIM$(STR$(I)) + ".dat"
  F = FREEFILE
  OPEN FN$ FOR INPUT AS #F
  LINE INPUT #F, L$
  CLOSE #F
  IF LEFT$(L$, 3) = "seq" THEN OK = OK + 1
NEXT I

FOR I = 1 TO 15
  KILL "slot_" + LTRIM$(STR$(I)) + ".dat"
NEXT I
PRINT "OK"; OK
END

FullTrap:
FullErr = ERR
RESUME NEXT
"#;
    let (out, _tmp) = compile_and_run_with_files(src, |_| Ok(())).unwrap();
    assert_eq!(lines(&out), vec!["FULL_ERR 67", "AFTER_CLOSE 1", "OK 15"]);
}

/// Stress test: deep recursion (500 frames) with local strings, fixed-length
/// strings, and local arrays in both SUB and FUNCTION.
#[test]
fn test_stress_deep_recursion_with_string_locals() {
    let src = r#"
FUNCTION SumDown&(BYVAL N&)
  DIM LocalFixed AS STRING * 16
  DIM LocalArr$(3)
  LocalFixed = LTRIM$(STR$(N&))
  LocalArr$(1) = LocalFixed + "!"
  IF N& <= 0 THEN
    SumDown& = 0
  ELSE
    SumDown& = N& + SumDown&(N& - 1)
  END IF
END FUNCTION

PRINT SumDown&(500)
"#;
    let out = compile_and_run(src).unwrap();
    assert_eq!(lines(&out), vec!["125250"]);
}

/// Stress test: repeated REDIM PRESERVE and module-level CLEAR cycles with
/// strings and record arrays must run in bounded memory (256 MB limit).
#[cfg(target_os = "linux")]
#[test]
fn test_stress_redim_preserve_and_clear_bounded_memory() {
    let src = r#"
TYPE Item
  Label AS STRING * 40
  Count AS LONG
END TYPE
FOR Cycle& = 1 TO 4000
  DIM S$(10)
  DIM R(10) AS Item
  FOR I% = 0 TO 10
    S$(I%) = STRING$(200, "a") + LTRIM$(STR$(I%))
    R(I%).Label = "item" + LTRIM$(STR$(I%))
    R(I%).Count = Cycle&
  NEXT I%
  REDIM PRESERVE S$(25)
  REDIM PRESERVE R(25)
  S$(20) = S$(0) + "z"
  R(20) = R(5)
  IF Cycle& = 4000 THEN
    PRINT "REDIM"; LEN(S$(20)); R(20).Count
    GOTO Done
  END IF
  ERASE S$, R
NEXT Cycle&
Done:
' Now hammer CLEAR 1500 times (~280 MB cumulative allocation if leaked).
OPEN "count.tmp" FOR OUTPUT AS #1
PRINT #1, 0
CLOSE #1
ClearTop:
OPEN "count.tmp" FOR INPUT AS #1
INPUT #1, N&
CLOSE #1
IF N& >= 1500 THEN GOTO ClearDone
DIM Big$(60)
FOR J% = 0 TO 60
  Big$(J%) = STRING$(3000, "q")
NEXT J%
OPEN "count.tmp" FOR OUTPUT AS #1
PRINT #1, N& + 1
CLOSE #1
CLEAR
GOTO ClearTop
ClearDone:
KILL "count.tmp"
PRINT "BOUNDED"; N&
"#;
    let run = crate::common::run_with_address_space_limit(src, 262144);
    run.assert_ran_to_completion("REDIM PRESERVE + CLEAR under 256 MB limit");
    assert_eq!(run.lines(), vec!["REDIM 202  4000", "BOUNDED 1500"]);
}
