//! Type system tests (conversion, promotion, truncation)

// Copyright (c) 2025-2026 Jeff Garzik
// SPDX-License-Identifier: MIT

use crate::common::compile_and_run;

#[test]
fn test_type_conversions() {
    // CINT, CLNG, CSNG, CDBL conversion functions
    let output = compile_and_run(
        r#"
PRINT CINT(3.7)
PRINT CLNG(3.7)
X! = CSNG(3): PRINT X!
Y# = CDBL(3): PRINT Y#
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "4", "cint rounds");
    assert_eq!(lines[1], "4", "clng rounds");
    assert_eq!(lines[2], "3", "csng");
    assert_eq!(lines[3], "3", "cdbl");
}

#[test]
fn test_truncation_and_assignment() {
    // Truncation and cross-type assignments
    let output = compile_and_run(
        r#"
PRINT CINT(3.1)
PRINT CINT(3.5)
PRINT CINT(3.9)
PRINT CINT(-3.1)
PRINT CINT(-3.5)
PRINT CINT(-3.9)
A% = 42: B& = A%: PRINT B&
A% = 42: B# = A%: PRINT B#
A# = 3.7: B% = A#: PRINT B%
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "3", "cint 3.1");
    assert_eq!(lines[1], "4", "cint 3.5");
    assert_eq!(lines[2], "4", "cint 3.9");
    assert_eq!(lines[3], "-3", "cint -3.1");
    assert_eq!(lines[4], "-4", "cint -3.5");
    assert_eq!(lines[5], "-4", "cint -3.9");
    assert_eq!(lines[6], "42", "int to long");
    assert_eq!(lines[7], "42", "int to double");
    assert_eq!(lines[8], "4", "double to int rounds");
}

#[test]
fn test_division_types() {
    // Division (/) always produces Double, integer division (\) produces Long
    let output = compile_and_run(
        r#"
A% = 7: B% = 2: PRINT A% / B%
A% = 7: B% = 2: PRINT A% \ B%
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "3.5", "division produces double");
    assert_eq!(lines[1], "3", "integer division");
}

#[test]
fn test_promotion_add() {
    // Type promotion for addition: int+long, int+single, int+double, long+single, long+double, single+double
    let output = compile_and_run(
        r#"
A% = 100: B& = 200: PRINT A% + B&
A% = 10: B! = 2.5: PRINT A% + B!
A% = 10: B# = 2.5: PRINT A% + B#
A& = 100: B! = 0.5: PRINT A& + B!
A& = 100: B# = 0.25: PRINT A& + B#
A! = 1.5: B# = 2.5: PRINT A! + B#
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "300", "int+long");
    assert_eq!(lines[1], "12.5", "int+single");
    assert_eq!(lines[2], "12.5", "int+double");
    assert_eq!(lines[3], "100.5", "long+single");
    assert_eq!(lines[4], "100.25", "long+double");
    assert_eq!(lines[5], "4", "single+double");
}

#[test]
fn test_promotion_sub() {
    // Type promotion for subtraction
    let output = compile_and_run(
        r#"
A% = 50: B& = 20: PRINT A% - B&
A% = 10: B! = 2.5: PRINT A% - B!
A% = 10: B# = 3.25: PRINT A% - B#
A& = 100: B! = 0.5: PRINT A& - B!
A& = 100: B# = 0.25: PRINT A& - B#
A! = 5.5: B# = 2.25: PRINT A! - B#
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "30", "int-long");
    assert_eq!(lines[1], "7.5", "int-single");
    assert_eq!(lines[2], "6.75", "int-double");
    assert_eq!(lines[3], "99.5", "long-single");
    assert_eq!(lines[4], "99.75", "long-double");
    assert_eq!(lines[5], "3.25", "single-double");
}

#[test]
fn test_promotion_mul() {
    // Type promotion for multiplication
    let output = compile_and_run(
        r#"
A% = 10: B& = 20: PRINT A% * B&
A% = 4: B! = 2.5: PRINT A% * B!
A% = 3: B# = 2.5: PRINT A% * B#
A& = 100: B! = 0.5: PRINT A& * B!
A& = 100: B# = 0.25: PRINT A& * B#
A! = 2.5: B# = 4.0: PRINT A! * B#
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "200", "int*long");
    assert_eq!(lines[1], "10", "int*single");
    assert_eq!(lines[2], "7.5", "int*double");
    assert_eq!(lines[3], "50", "long*single");
    assert_eq!(lines[4], "25", "long*double");
    assert_eq!(lines[5], "10", "single*double");
}

#[test]
fn test_promotion_div_intdiv_mod() {
    // Type promotion for division, integer division, and mod
    let output = compile_and_run(
        r#"
A% = 7: B& = 2: PRINT A% / B&
A% = 5: B! = 2.0: PRINT A% / B!
A& = 9: B! = 2.0: PRINT A& / B!
A& = 11: B# = 4.0: PRINT A& / B#
A! = 7.0: B# = 2.0: PRINT A! / B#
A% = 17: B& = 5: PRINT A% \ B&
A% = 17: B! = 5.0: PRINT A% \ B!
A& = 25: B# = 7.0: PRINT A& \ B#
A! = 100.0: B# = 30.0: PRINT A! \ B#
A% = 17: B& = 5: PRINT A% MOD B&
A% = 17: B! = 5.0: PRINT A% MOD B!
A& = 25: B# = 7.0: PRINT A& MOD B#
A! = 100.0: B# = 30.0: PRINT A! MOD B#
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "3.5", "int/long");
    assert_eq!(lines[1], "2.5", "int/single");
    assert_eq!(lines[2], "4.5", "long/single");
    assert_eq!(lines[3], "2.75", "long/double");
    assert_eq!(lines[4], "3.5", "single/double");
    assert_eq!(lines[5], "3", "int\\long");
    assert_eq!(lines[6], "3", "int\\single");
    assert_eq!(lines[7], "3", "long\\double");
    assert_eq!(lines[8], "3", "single\\double");
    assert_eq!(lines[9], "2", "int mod long");
    assert_eq!(lines[10], "2", "int mod single");
    assert_eq!(lines[11], "4", "long mod double");
    assert_eq!(lines[12], "10", "single mod double");
}

#[test]
fn test_promotion_pow() {
    // Type promotion for power operation
    let output = compile_and_run(
        r#"
A% = 2: B& = 8: PRINT A% ^ B&
A% = 4: B! = 0.5: PRINT A% ^ B!
A% = 2: B# = 3.0: PRINT A% ^ B#
A& = 9: B! = 0.5: PRINT A& ^ B!
A& = 3: B# = 4.0: PRINT A& ^ B#
A! = 2.0: B# = 10.0: PRINT A! ^ B#
A% = 10: B& = 20: C! = 0.5: D# = 100.0: PRINT A% + B& * C! + D#
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "256", "int^long");
    assert_eq!(lines[1], "2", "int^single");
    assert_eq!(lines[2], "8", "int^double");
    assert_eq!(lines[3], "3", "long^single");
    assert_eq!(lines[4], "81", "long^double");
    assert_eq!(lines[5], "1024", "single^double");
    assert_eq!(lines[6], "120", "mixed expression");
}

/// User-defined TYPE records: declaration, field access, and mixed field types.
#[test]
fn test_type_records() {
    let output = compile_and_run(
        "TYPE Rec\nI AS INTEGER\nL AS LONG\nS AS SINGLE\nD AS DOUBLE\nN AS STRING * 20\nEND TYPE\nDIM R AS Rec\nPRINT R.I\nR.I = 7\nR.L = 100000\nR.S = 2.5\nR.D = 1.25\nR.N = \"hello\"\nPRINT R.I; R.L; R.S; R.D\nPRINT R.N; LEN(R.N)\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "0", "a record starts zeroed");
    assert_eq!(
        lines[1], "7  100000  2.5  1.25",
        "each field keeps its own type"
    );
    // A `STRING * 20` field holds twenty characters whatever it is given, so
    // "hello" is space-padded and LEN is 20. This asserted "hello5" while
    // assignment stored the source verbatim and the declared width did nothing.
    assert_eq!(lines[2], "hello                20");
}

/// A TYPE may contain another TYPE, to any depth.
#[test]
fn test_nested_records() {
    let output = compile_and_run(
        "TYPE Point\nX AS INTEGER\nY AS INTEGER\nEND TYPE\nTYPE Rect\nTL AS Point\nBR AS Point\nEND TYPE\nDIM B AS Rect\nB.TL.X = 1\nB.TL.Y = 2\nB.BR.X = 9\nB.BR.Y = 8\nPRINT B.TL.X; B.TL.Y; B.BR.X; B.BR.Y\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "1  2  9  8");
}

/// Assigning one record to another copies it, rather than aliasing.
#[test]
fn test_whole_record_assignment() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nY AS INTEGER\nEND TYPE\nDIM A AS P\nDIM B AS P\nB.X = 3\nB.Y = 4\nA = B\nPRINT A.X; A.Y\nB.X = 99\nPRINT A.X\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, vec!["3  4", "3"], "A kept its own copy");
}

/// Arrays of records, including a nested field and a string field. The
/// fixed-length field holds its full width, padded with spaces, as it does in
/// a record that is not an array element.
#[test]
fn test_arrays_of_records() {
    let output = compile_and_run(
        "TYPE Person\nNM AS STRING * 20\nAGE AS INTEGER\nEND TYPE\nDIM P(2) AS Person\nP(0).NM = \"Alice\"\nP(0).AGE = 30\nP(1).NM = \"Bob\"\nP(1).AGE = 25\nPRINT P(0).NM; P(0).AGE\nPRINT P(1).NM; P(1).AGE\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(
        lines,
        vec![
            format!("{:<20} 30", "Alice").as_str(),
            format!("{:<20} 25", "Bob").as_str()
        ]
    );
}

/// A record array indexed by a loop variable.
#[test]
fn test_record_array_in_loop() {
    let output = compile_and_run(
        "TYPE P\nN AS INTEGER\nEND TYPE\nDIM A(4) AS P\nFOR I = 0 TO 4\nA(I).N = I * I\nNEXT I\nFOR I = 0 TO 4\nPRINT A(I).N;\nNEXT I\nPRINT \"\"\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "0  1  4  9  16");
}

/// A module-level record is shared with procedures, like any other global.
#[test]
fn test_record_visible_in_procedure() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nEND TYPE\nDIM SHARED G AS P\nSUB Bump\nG.X = G.X + 1\nEND SUB\nG.X = 5\nBump\nBump\nPRINT G.X\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "7");
}

/// A record declared inside a procedure is local to it and zeroed each call.
#[test]
fn test_local_record_is_fresh_each_call() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nEND TYPE\nSUB T\nDIM L AS P\nPRINT L.X\nL.X = 9\nEND SUB\nT\nT\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, vec!["0", "0"]);
}

/// A record parameter's frame slot must not outlive its procedure.
///
/// Storage for typed variables used to live in one map that `gen_procedure`
/// never cleared, so a later procedure -- or module-level code -- resolved the
/// name to the earlier procedure's frame offset and read stack garbage.
#[test]
fn test_record_storage_does_not_leak_between_procedures() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nEND TYPE\nDIM SHARED G AS P\nSUB First(G AS P)\nPRINT G.X\nEND SUB\nSUB Second\nPRINT G.X\nEND SUB\nG.X = 7\nSecond\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "7");
}

/// Two procedures each declaring a local record must get distinct slots, and
/// neither may inherit the other's.
#[test]
fn test_local_records_in_sibling_procedures() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nY AS INTEGER\nEND TYPE\nSUB A(Z AS P)\nPRINT Z.X\nEND SUB\nSUB B\nDIM Z AS P\nZ.X = 5\nZ.Y = 6\nPRINT Z.X; Z.Y\nEND SUB\nB\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "5  6");
}

/// A record is passed to a procedure by value: the callee gets the address of
/// the caller's copy and copies it into a local slot, so changes do not escape.
#[test]
fn test_record_parameters() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nY AS INTEGER\nEND TYPE\nSUB Show(V AS P)\nPRINT V.X; V.Y\nV.X = 99\nEND SUB\nSUB Look(BYVAL V AS P)\nV.Y = 0\nEND SUB\nDIM A AS P\nA.X = 7\nA.Y = 8\nShow(A)\nPRINT A.X\nLook A\nPRINT A.Y\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(
        lines,
        vec!["7  8", "99", "8"],
        "by reference the caller's record changes; BYVAL, it does not"
    );
}

/// A record parameter mixed with ordinary ones, and a nested record.
#[test]
fn test_record_parameter_mixed_and_nested() {
    let output = compile_and_run(
        "TYPE Pt\nX AS INTEGER\nEND TYPE\nTYPE Bx\nTL AS Pt\nEND TYPE\nSUB T(A, V AS Bx, B)\nPRINT A; V.TL.X; B\nEND SUB\nDIM Q AS Bx\nQ.TL.X = 5\nT(1, Q, 2)\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "1  5  2");
}

/// `AS` also gives a plain variable or parameter a declared type.
#[test]
fn test_as_typed_variables() {
    let output = compile_and_run(
        "DIM N AS INTEGER\nDIM S AS STRING * 10\nN = 42\nS = \"hi\"\nPRINT N; S\nPRINT N * 2\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    // `S` is `STRING * 10`, so "hi" is padded to ten characters.
    assert_eq!(lines, vec!["42 hi", "84"]);
}

/// A typed parameter, and a FUNCTION with a declared result type.
#[test]
fn test_as_typed_parameters_and_result() {
    let output = compile_and_run(
        "SUB T(N AS INTEGER, S AS STRING)\nPRINT N; S\nEND SUB\nFUNCTION F AS INTEGER\nF = 42\nEND FUNCTION\nT(7, \"hi\")\nPRINT F\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, vec!["7 hi", "42"]);
}

/// A record variable may be assigned from an array element, whose address is
/// only known at run time.
#[test]
fn test_record_assignment_from_array_element() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nY AS INTEGER\nEND TYPE\nDIM A(2) AS P\nDIM One AS P\nA(1).X = 3\nA(1).Y = 4\nOne = A(1)\nPRINT One.X; One.Y\nA(1).X = 99\nPRINT One.X\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, vec!["3  4", "3"], "the copy is independent");
}

/// A record argument may be any record lvalue, not only a plain variable.
///
/// The callee is handed the address of the caller's copy; `A(1)` used to miss
/// that path entirely and pass a float, which the prologue then dereferenced.
#[test]
fn test_record_argument_from_array_element() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nEND TYPE\nSUB Show(V AS P)\nPRINT V.X\nEND SUB\nDIM A(3) AS P\nA(1).X = 9\nA(2).X = 4\nShow A(1)\nShow A(2)\n",
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, vec!["9", "4"]);
}

/// The same for a nested record reached through a field path.
#[test]
fn test_record_argument_from_nested_field() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nEND TYPE\nTYPE Q\nI AS P\nEND TYPE\nSUB Show(V AS P)\nPRINT V.X\nEND SUB\nDIM W AS Q\nW.I.X = 4\nShow W.I\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "4");
}

/// A `STRING * n` field always holds exactly n characters.
///
/// Assignment stored the source verbatim, so the declared width did nothing at
/// all: a longer value was kept whole and a shorter one stayed short. That is
/// the entire purpose of a fixed-length string, and it is what makes a record
/// laid out over a random-access file line up.
#[test]
fn test_fixed_length_string_pads_and_truncates() {
    let output = compile_and_run(
        r#"
TYPE R
  N AS STRING * 5
END TYPE
DIM P AS R
P.N = "abcdefgh"
PRINT "["; P.N; "]"
PRINT LEN(P.N)
P.N = "ab"
PRINT "["; P.N; "]"
PRINT LEN(P.N)
P.N = ""
PRINT "["; P.N; "]"
PRINT LEN(P.N)
P.N = "exact"
PRINT "["; P.N; "]"
PRINT LEN(P.N)
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(
        lines,
        &[
            "[abcde]", "5", "[ab   ]", "5", "[     ]", "5", "[exact]", "5"
        ]
    );
}

/// The same for a standalone `DIM ... AS STRING * n`, and it compares equal to
/// the padded text.
#[test]
fn test_fixed_length_string_variable() {
    let output = compile_and_run(
        r#"
DIM S AS STRING * 4
S = "xy"
PRINT "["; S; "]"
PRINT S = "xy  "
PRINT LEN(S)
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, &["[xy  ]", "-1", "4"]);
}

/// `DEFINT A-Z` and friends set the default type for unsuffixed names.
///
/// `DEFINT A-Z` is the idiomatic first line of a great many listings; without
/// it every unsuffixed variable is a Double, which changes both arithmetic and
/// what PRINT shows.
#[test]
fn test_defint_sets_the_default_type() {
    let output = compile_and_run(
        r#"
DEFINT A-Z
X = 7 / 2
PRINT X
Y = 3.7
PRINT Y
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    // Assignment to an integer rounds half to even, as in QuickBASIC.
    assert_eq!(lines, &["4", "4"], "7/2 is 3.5 and rounds to 4, 3.7 to 4");
}

/// A suffix always wins over the default.
#[test]
fn test_suffix_overrides_the_default_type() {
    let output = compile_and_run(
        r#"
DEFINT A-Z
X = 3.7
X# = 3.7
PRINT X
PRINT X#
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, &["4", "3.7"], "X is INTEGER, X# is DOUBLE");
}

/// Each of the five spellings, over its own letter range.
#[test]
fn test_all_def_type_statements() {
    let output = compile_and_run(
        r#"
DEFINT I-J
DEFLNG L
DEFSNG S
DEFDBL D
DEFSTR T
I = 3.7
L = 100000.9
S = 1 / 3
D = 1 / 3
T = "text"
PRINT I
PRINT L
PRINT S
PRINT D
PRINT T
PRINT LEN(T)
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines[0], "4", "DEFINT");
    assert_eq!(lines[1], "100001", "DEFLNG");
    assert_eq!(lines[2], ".3333333", "DEFSNG carries 7 digits");
    assert_eq!(
        lines[3], ".3333333333333333",
        "DEFDBL carries full precision"
    );
    assert_eq!(lines[4], "text", "DEFSTR");
    assert_eq!(lines[5], "4", "and a DEFSTR name is a string to LEN");
}

/// In GW-BASIC a defaulted name and the explicitly suffixed one are the same
/// variable, so `DEFINT A` makes `A` and `A%` refer to one storage location.
#[test]
fn test_defaulted_and_suffixed_names_are_the_same_variable() {
    let output = compile_and_run(
        r#"
DEFINT A
A = 5
PRINT A%
A% = 9
PRINT A
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, &["5", "9"]);
}

/// A single letter, a range, and several clauses on one statement.
#[test]
fn test_def_type_ranges() {
    let output = compile_and_run(
        r#"
DEFINT A, C-E
A = 1.7
B = 1.7
C = 1.7
E = 1.7
F = 1.7
PRINT A; B; C; E; F
"#,
    )
    .unwrap();
    assert_eq!(
        output.trim(),
        "2  1.7  2  2  1.7",
        "A, C and E are INTEGER; B and F stay DOUBLE"
    );
}

/// The default applies inside procedures too, and to arrays.
#[test]
fn test_def_type_reaches_arrays_and_procedures() {
    let output = compile_and_run(
        r#"
DEFINT A-Z
DIM V(3)
V(1) = 9.7
PRINT V(1)
SUB Show(N)
  PRINT N
END SUB
Show 4.6
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(
        lines,
        &["10", "5"],
        "array elements and parameters both default, and round"
    );
}

/// A builtin's name is not a variable and must not be re-typed by DEF*.
#[test]
fn test_def_type_does_not_touch_builtins() {
    let output = compile_and_run(
        r#"
DEFSTR A-Z
PRINT LEN("abcd")
PRINT SQR(16)
PRINT MID$("hello", 2, 3)
"#,
    )
    .unwrap();
    let lines = crate::common::lines(&output);
    assert_eq!(lines, &["4", "4", "ell"]);
}

/// Assigning one element of an array of records to another, or to and from
/// a record variable, copies the whole record -- string fields included --
/// so the two never share a string.
#[test]
fn test_record_element_assignment_copies() {
    let output = compile_and_run(
        "TYPE R\nN AS STRING * 5\nV AS INTEGER\nEND TYPE\nDIM P(3) AS R\nDIM Q AS R\n\
         P(1).N = \"one\": P(1).V = 1\nP(2) = P(1)\nP(1).N = \"uno\"\nQ = P(2)\nP(3) = Q\nQ.N = \"q\"\n\
         PRINT P(1).N; P(1).V; P(2).N; P(2).V; P(3).N; P(3).V; Q.N\n",
    )
    .unwrap();
    assert_eq!(output.trim(), "uno   1 one   1 one   1 q");
}

/// SWAP exchanges whole records -- variables, array elements and nested
/// record fields -- and a fixed-length string keeps its width when it swaps
/// with an ordinary string.
#[test]
fn test_swap_records_and_fixed_strings() {
    let output = compile_and_run(
        "TYPE P\nX AS INTEGER\nN AS STRING * 4\nEND TYPE\nDIM Q AS P, R AS P, A(2) AS P\n\
         Q.X = 1: Q.N = \"q\": R.X = 2: R.N = \"r\"\nSWAP Q, R\nPRINT Q.X; Q.N; R.X; R.N\n\
         A(1) = Q: SWAP A(1), R: PRINT A(1).X; R.X\n\
         DIM F AS STRING * 3\nF = \"abc\": S$ = \"longer\"\nSWAP F, S$\nPRINT \"[\"; F; \"][\"; S$; \"]\"; LEN(F)\n",
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&output),
        vec!["2 r    1 q", "1  2", "[lon][abc] 3"]
    );
}

/// A fixed-length string's width may be a CONST, as QuickBASIC allows.
///
/// The parser took only a number after `STRING *`, so `CONST W = 20: DIM S AS
/// STRING * W` -- the usual way to keep a record's widths in one place -- was
/// "Expected a positive length after STRING *, got identifier 'W'".
#[test]
fn test_fixed_length_string_width_from_a_const() {
    let output = compile_and_run(
        r#"
CONST W = 5
CONST NW% = 3
DIM S AS STRING * W
S = "ab"
PRINT "["; S; "]"; LEN(S)
TYPE R
  N AS STRING * NW%
  V AS INTEGER
END TYPE
DIM P AS R
P.N = "abcdef": P.V = 7
PRINT "["; P.N; "]"; P.V
"#,
    )
    .unwrap();
    assert_eq!(crate::common::lines(&output), &["[ab   ] 5", "[abc] 7"]);
}

/// The CONST must come first and be a positive whole number, and saying
/// which rule was broken is the point.
#[test]
fn test_fixed_length_string_width_const_rules() {
    let cases = [
        (
            "DIM S AS STRING * W\nCONST W = 5\n",
            "not a CONST defined before",
        ),
        ("DIM S AS STRING * W\n", "not a CONST defined before"),
        (
            "CONST W = 0\nDIM S AS STRING * W\n",
            "positive whole number",
        ),
        (
            "CONST W = -4\nDIM S AS STRING * W\n",
            "positive whole number",
        ),
        (
            "CONST W = 2.5\nDIM S AS STRING * W\n",
            "positive whole number",
        ),
        (
            "CONST W = \"x\"\nDIM S AS STRING * W\n",
            "positive whole number",
        ),
        (
            "CONST W = 4\nTYPE R\nN AS STRING * Z\nEND TYPE\n",
            "not a CONST defined before",
        ),
    ];
    for (source, expected) in cases {
        let err =
            crate::common::compile_only(source).expect_err(&format!("{source:?} must be refused"));
        assert!(
            err.contains(expected),
            "{source:?}: expected {expected:?}, got:\n{}",
            err.stderr
        );
        assert!(err.is_clean_rejection());
    }
}

/// A plain `AS STRING` is a variable-length string, exactly what a `$` suffix
/// is, for a variable, an array, a parameter and a FUNCTION result.
///
/// It was refused everywhere with "A STRING field needs a fixed length",
/// which is the rule for a TYPE field and only for one.
#[test]
fn test_plain_as_string_is_a_variable_length_string() {
    let output = compile_and_run(
        r#"
DIM S AS STRING
S = "hi"
S = S + " there"
PRINT S; LEN(S); UCASE$(S); MID$(S, 4)
IF S = "hi there" THEN PRINT "equal"
DIM A$(2) AS STRING
A$(1) = "one": A$(2) = A$(1) + "+"
PRINT A$(1); A$(2); LEN(A$(0))
DIM T$
T$ = S
SWAP S, T$
PRINT S
"#,
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&output),
        &["hi there 8 HI THEREthere", "equal", "oneone+ 0", "hi there"]
    );
}

#[test]
fn test_plain_as_string_parameters_and_result() {
    let output = compile_and_run(
        r#"
SUB Shout (T AS STRING)
  T = UCASE$(T) + "!"
END SUB
SUB Keep (BYVAL T AS STRING)
  T = "lost"
  PRINT T
END SUB
FUNCTION Twice (T AS STRING) AS STRING
  Twice = T + T
END FUNCTION
FUNCTION Greet AS STRING
  Greet = "hello"
END FUNCTION
A$ = "hey"
Shout A$
PRINT A$
DIM B AS STRING
B = "bee"
Shout B
PRINT B
Keep B
PRINT B
PRINT Twice("ab"); LEN(Twice(B)); Greet; UCASE$(Greet)
C$ = Twice(Greet)
PRINT C$
"#,
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&output),
        &[
            "HEY!",
            "BEE!",
            "lost",
            "BEE!",
            "abab 8 helloHELLO",
            "hellohello"
        ]
    );
}

/// A string is a string whichever way it was declared, so a number cannot be
/// stored in one declared `AS STRING`, nor a string in one declared `AS
/// INTEGER` -- the declared type used to go unchecked on assignment.
#[test]
fn test_declared_types_are_checked_on_assignment() {
    for (source, expected) in [
        (
            "DIM S AS STRING\nS = 5\n",
            "cannot assign numeric value to string",
        ),
        (
            "DIM S AS STRING * 4\nS = 5\n",
            "cannot assign numeric value to string",
        ),
        (
            "DIM N AS INTEGER\nN = \"x\"\n",
            "cannot assign string value to numeric",
        ),
        (
            "FUNCTION F AS STRING\nF = 1\nEND FUNCTION\n",
            "cannot assign numeric value to string",
        ),
        (
            "FUNCTION F AS STRING\nF = \"x\"\nEND FUNCTION\nX = F\n",
            "cannot assign string value to numeric",
        ),
        // An array's elements have its declared type.
        (
            "DIM A(3) AS STRING\nA(1) = 5\n",
            "cannot assign numeric value to string",
        ),
    ] {
        let err =
            crate::common::compile_only(source).expect_err(&format!("{source:?} must be refused"));
        assert!(
            err.contains(expected),
            "{source:?}: expected {expected:?}, got:\n{}",
            err.stderr
        );
    }
}

/// Only a TYPE field needs a fixed length, and the message still says so.
#[test]
fn test_plain_as_string_field_is_refused() {
    let err = crate::common::compile_only(
        "TYPE R\nN AS STRING\nV AS INTEGER\nEND TYPE\nDIM P AS R\nP.V = 1\n",
    )
    .expect_err("a TYPE field needs a fixed length");
    assert!(
        err.contains("A STRING field needs a fixed length"),
        "got:\n{}",
        err.stderr
    );
    // One diagnostic, not a cascade: the rest of the TYPE still parses.
    assert!(err.contains("1 error"), "got:\n{}", err.stderr);
}

/// A fixed-length string has its width from the start, as in QuickBASIC,
/// which fills it with CHR$(0) until it is first assigned: a variable, an
/// array element, a record field, and a procedure's local alike.
#[test]
fn test_unassigned_fixed_length_string_has_its_width() {
    let out = compile_and_run(
        r#"
TYPE R
  N AS STRING * 3
END TYPE
DIM F AS STRING * 5
DIM A(2) AS STRING * 4
DIM T AS R
DIM U(1) AS R
PRINT LEN(F); LEN(A(1)); LEN(T.N); LEN(U(0).N)
PRINT ASC(F); ASC(T.N); ASC(MID$(A(2), 4))
F = "ab"
PRINT "["; F; "]"
SUB S
  DIM L AS STRING * 6
  PRINT LEN(L)
END SUB
S
"#,
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        vec!["5  4  3  3", "0  0  0", "[ab   ]", "6"]
    );
}

/// A scalar declared `AS INTEGER`, `AS LONG`, `AS SINGLE` or `AS DOUBLE`
/// has its declared type whatever its name says, wherever it lives: an SSA
/// value when nothing else can reach it, memory when something can.
#[test]
fn test_typed_scalars_keep_their_declared_type() {
    let run = |src: &str| crate::common::compile_and_run_raw(src, "").expect("must compile");

    // An unsuffixed INTEGER rounds half to even, and overflows past 32767.
    let r = run("DIM X AS INTEGER\nX = 2.5: PRINT X\nX = 3.5: PRINT X\nX = 40000: PRINT X\n");
    assert_eq!(r.lines(), &["2", "4"]);
    assert!(r.stderr.contains("Overflow in 4"), "{:?}", r.stderr);
    assert_eq!(r.exit_code, Some(1));

    let r = run("DIM L AS LONG\nL = 2147483647: PRINT L\nL = L + 1: PRINT L\n");
    assert_eq!(r.lines(), &["2147483647"]);
    assert!(r.stderr.contains("Overflow in 3"), "{:?}", r.stderr);
    assert_eq!(r.exit_code, Some(1));

    let out =
        compile_and_run("DIM F AS SINGLE, D AS DOUBLE\nF = 1 / 3: D = 1 / 3: PRINT F: PRINT D\n")
            .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        &[".3333333", ".3333333333333333"]
    );
}

/// Typed scalars through GOTO into a loop, recursion, FOR, SWAP, INPUT and
/// READ, and a DIM run again in a loop -- which never re-zeroes.
#[test]
fn test_typed_scalars_in_control_flow() {
    let cases: &[(&str, &[&str])] = &[
        (
            "DIM K AS INTEGER, N AS LONG\nGOTO 20\n10 N = N + 100\n20 FOR K = 1 TO 3\n\
             30 N = N + K\n40 NEXT K\nIF N < 100 THEN GOTO 10\nPRINT N; K\n",
            &["112  4"],
        ),
        // Each call has a T of its own, starting at 0.
        (
            "PRINT F(4)\nFUNCTION F(N%)\nDIM T AS LONG\nT = T + N%\n\
             IF N% > 1 THEN T = T + F(N% - 1)\nF = T\nEND FUNCTION\n",
            &["10"],
        ),
        (
            "CALL P: CALL P\nSUB P\nDIM X AS INTEGER\nPRINT X\nX = 5\nEND SUB\n",
            &["0", "0"],
        ),
        (
            "DIM K AS LONG\nFOR K = 1 TO 10: S = S + K: NEXT\nPRINT S; K\n",
            &["55  11"],
        ),
        (
            "DIM A AS INTEGER, B AS INTEGER\nA = 1: B = 2: SWAP A, B: PRINT A; B\n\
             C% = 9: SWAP A, C%: PRINT A; C%\n",
            &["2  1", "9  2"],
        ),
        (
            "DIM Z AS LONG, G AS SINGLE\nREAD Z, G: PRINT Z; G\nDATA 123456, 2.5\n",
            &["123456  2.5"],
        ),
        (
            "FOR I = 1 TO 3\nDIM X AS INTEGER\nX = X + 1\nPRINT X\nNEXT\n",
            &["1", "2", "3"],
        ),
    ];
    for (src, want) in cases {
        let out = compile_and_run(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
        assert_eq!(&crate::common::lines(&out), want, "{src}");
    }

    let out = crate::common::compile_and_run_with_stdin(
        "DIM X AS INTEGER, Y AS SINGLE\nINPUT X, Y\nPRINT X; Y\n",
        "7.5, 2.25\n",
    )
    .unwrap();
    // Windows ends the line with CRLF.
    assert!(
        out.replace("\r\n", "\n").ends_with(" 8  2.25 \n"),
        "{out:?}"
    );
}

/// Typed scalars something else can reach stay in memory and behave so: one
/// passed by reference sees the SUB's change, a DIM SHARED one the SUB's
/// update, and a STATIC one keeps its value between calls.
#[test]
fn test_reachable_typed_scalars() {
    let cases: &[(&str, &[&str])] = &[
        (
            "DIM X AS INTEGER\nX = 5: CALL P(X): PRINT X\nSUB P(A AS INTEGER)\nA = A * 2\nEND SUB\n",
            &["10"],
        ),
        (
            "DIM SHARED X AS LONG\nX = 7: CALL P: PRINT X\nSUB P\nX = X + 1\nEND SUB\n",
            &["8"],
        ),
        (
            "CALL P: CALL P: CALL P\nSUB P\nSTATIC N AS INTEGER\nN = N + 1: PRINT N\nEND SUB\n",
            &["1", "2", "3"],
        ),
    ];
    for (src, want) in cases {
        let out = compile_and_run(src).unwrap_or_else(|e| panic!("{src}\n{e}"));
        assert_eq!(&crate::common::lines(&out), want, "{src}");
    }
}

/// LSET/RSET on an unassigned fixed-length string must allocate its own buffer
/// rather than overwriting the shared global `_fixed_nuls`.
#[test]
fn test_lset_rset_on_unassigned_fixed_string_does_not_corrupt_others() {
    let out = compile_and_run(
        "DIM A$ AS STRING * 5\n\
         DIM B$ AS STRING * 5\n\
         LSET A$ = \"HELLO\"\n\
         PRINT A$; \"|\"; ASC(B$)\n\
         DIM C$ AS STRING * 5\n\
         RSET C$ = \"XY\"\n\
         PRINT C$; \"|\"; ASC(B$)\n",
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), vec!["HELLO| 0", "XY| 0"]);
}

/// Passing an array declared with `AS T` to a procedure expecting a different
/// `AS` element type (scalar or TYPE) must be rejected by sema.
#[test]
fn test_array_argument_checks_declared_as_type() {
    for src in [
        "DIM A(5) AS INTEGER\nCALL P(A())\nSUB P(X() AS DOUBLE)\nEND SUB\n",
        "TYPE T1\nX AS INTEGER\nEND TYPE\nTYPE T2\nX AS DOUBLE\nEND TYPE\n\
         DIM A(5) AS T1\nCALL P(A())\nSUB P(X() AS T2)\nEND SUB\n",
        "TYPE T1\nX AS INTEGER\nEND TYPE\n\
         DIM A(5) AS T1\nCALL P(A())\nSUB P(X() AS DOUBLE)\nEND SUB\n",
    ] {
        let err = crate::common::compile_only(src).expect_err(src);
        assert!(err.is_clean_rejection(), "{src}: {}", err.stderr);
        assert!(err.contains("wrong type"), "{src}: {}", err.stderr);
    }
}

/// Using an array of records textually before its `DIM` (reached via GOTO)
/// must know the record element stride without panicking in codegen.
#[test]
fn test_record_array_used_before_textual_dim() {
    let out = compile_and_run(
        "TYPE Rec\n\
             X AS LONG\n\
             Y AS LONG\n\
         END TYPE\n\
         GOTO Make\n\
         UseIt:\n\
         PRINT R(1).X; R(1).Y\n\
         END\n\
         Make:\n\
         DIM R(3) AS Rec\n\
         R(1).X = 42\n\
         R(1).Y = 99\n\
         GOTO UseIt\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "42  99");
}

/// Whole-record assignment from a nested record field copies the record, and
/// assigning a non-record or mismatched record to a record array element is
/// rejected by sema.
#[test]
fn test_record_assignment_from_nested_field_and_array_type_check() {
    let out = compile_and_run(
        "TYPE Inner\n\
             A AS INTEGER\n\
             S AS STRING * 3\n\
         END TYPE\n\
         TYPE Outer\n\
             Child AS Inner\n\
         END TYPE\n\
         DIM O AS Outer\n\
         DIM I AS Inner\n\
         O.Child.A = 7\n\
         O.Child.S = \"XYZ\"\n\
         I = O.Child\n\
         PRINT I.A; I.S\n",
    )
    .unwrap();
    assert_eq!(out.trim(), "7 XYZ");

    for bad in [
        "TYPE T1\nX AS INTEGER\nEND TYPE\nDIM A(2) AS T1\nA(1) = 42\n",
        "TYPE T1\nX AS INTEGER\nEND TYPE\nTYPE T2\nX AS INTEGER\nEND TYPE\n\
         DIM A(2) AS T1\nDIM B AS T2\nA(1) = B\n",
    ] {
        let err = crate::common::compile_only(bad).expect_err(bad);
        assert!(err.is_clean_rejection(), "{bad}: {}", err.stderr);
    }
}

/// `DEFINT`/`DEF*` must not rewrite names explicitly declared with `AS`
/// (scalars, records, arrays, or procedure parameters).
#[test]
fn test_def_type_preserves_as_declared_vars_records_and_params() {
    let out = compile_and_run(
        "DEFINT A-Z\n\
         TYPE Point\n\
             X AS DOUBLE\n\
             Y AS DOUBLE\n\
         END TYPE\n\
         DIM SHARED G AS STRING\n\
         DIM S AS STRING\n\
         DIM P AS Point\n\
         DIM Arr(2) AS STRING\n\
         S = \"hi\"\n\
         G = \"glob\"\n\
         P.X = 1.5\n\
         P.Y = 2.5\n\
         Arr(1) = \"elem\"\n\
         CALL Show(S, P)\n\
         PRINT G; \"|\"; Arr(1)\n\
         END\n\
         SUB Show(T AS STRING, Q AS Point)\n\
             DIM LocStr AS STRING\n\
             LocStr = T + \"!\"\n\
             PRINT LocStr; Q.X; Q.Y\n\
         END SUB\n",
    )
    .unwrap();
    assert_eq!(
        crate::common::lines(&out),
        vec!["hi! 1.5  2.5", "glob|elem"]
    );
}

/// Scalar `A` and array `A()` live in separate namespaces even when declared
/// with `AS` types.
#[test]
fn test_scalar_and_array_typed_namespaces_stay_separate() {
    let out = compile_and_run(
        "DIM A AS STRING * 4\n\
         DIM A(3) AS INTEGER\n\
         A = \"HI\"\n\
         A(1) = 42\n\
         PRINT \"[\"; A; \"]\"; A(1)\n\
         DIM B(3) AS STRING * 3\n\
         B = 7.5\n\
         B(1) = \"OK\"\n\
         PRINT B; \"[\"; B(1); \"]\"\n",
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), vec!["[HI  ] 42", "7.5 [OK ]"]);
}

/// Review finding #3: under `DEFINT`, an untyped parameter in `DEF FN`, `SUB`,
/// or `FUNCTION` shadows a module-level `AS DOUBLE` variable and must receive
/// the `DEF*` default type rather than binding to the module variable.
#[test]
fn test_def_type_untyped_param_shadows_module_as_var() {
    let out = compile_and_run(
        r#"
DEFINT A-Z
DIM SHARED X AS DOUBLE
X = 50
DEF FNA(X) = X + 1
PRINT FNA(3)
K = 7
CALL ShowParam(K)
PRINT GetParam(9)
PRINT X
END
SUB ShowParam(X)
    PRINT X
END SUB
FUNCTION GetParam(X)
    GetParam = X * 2
END FUNCTION
"#,
    )
    .unwrap();
    assert_eq!(crate::common::lines(&out), vec!["4", "7", "18", "50"]);
}
