//! File-local modules: plain and dotted names, with an `as ... end` or a
//! braced body (atto-spec import-selectors-v1).
use atto_rust::{compile, evaluate, parse, Error};

fn run(source: &str) -> i64 {
    compile(source).unwrap_or_else(|e| panic!("{source}: {e:?}"));
    evaluate(&parse(source).unwrap()).unwrap()
}
fn rejected(source: &str, code: &'static str) {
    assert_eq!(compile(source).unwrap_err(), Error::Module(code), "{source}");
}

#[test]
fn both_body_forms_run_for_plain_and_dotted_names() {
    for name in ["foo", "foo.bar", "foo.bar.baz", "a.b.c.d.e.f.g.h", "foo . bar"] {
        for (open, close) in [("as", "end"), ("{", "}")] {
            for define in ["define module", "define pub module"] {
                let source = format!(
                    "{define} {name} {open} pub fnc sub(int a, int b): int {{ return a - b; }} {close}
                     fnc inc(int x): int {{ return x + 1; }}
                     pub fnc main(): int {{ const y = {name}.sub(50, 9); return inc(y); }}");
                assert_eq!(run(&source), 42, "{source}");
            }
        }
    }
}

#[test]
fn a_dotted_name_is_one_flat_name() {
    assert_eq!(run("define module foo { pub fnc f(): int { return 1; } }
        define module foo.bar { pub fnc f(): int { return 10; } pub fnc baz(): int { return 100; } }
        define module foo.bar.baz as pub fnc f(): int { return 1000; } end
        define module foo_bar { pub fnc f(): int { return 10000; } }
        pub fnc main(): int { return foo.f() + foo.bar.f() + foo.bar.baz() + foo.bar.baz.f() + foo_bar.f(); }"),
        11111);
}

#[test]
fn members_work_as_references_and_pipeline_stages() {
    let module = "define module a.b { pub fnc sub(int x, int y): int { return x - y; } pub fnc inc(int x): int { return x + 1; } }";
    for (body, expected) in [
        ("const f = a.b.sub::ref; return f(47, 5);", 42),
        ("return a.b.sub::do 47, 5;", 42),
        ("return a.b.sub::arity!;", 2),
        ("return a.b.sub::do 26, 5 |> a.b.sub(4) |> a.b.inc;", 18),
    ] {
        assert_eq!(run(&format!("{module} pub fnc main(): int {{ {body} }}")), expected, "{body}");
    }
}

#[test]
fn a_path_and_a_local_with_the_same_first_name_are_ambiguous() {
    let module = "define module foo.bar { pub fnc f(): int { return 42; } }";
    rejected(&format!("{module} pub fnc main(): int {{ const foo = 1; return foo.bar.f() + foo; }}"),
        "E_MODULE_PATH_AMBIGUOUS");
    // A function that does not use the path keeps the name.
    assert_eq!(run(&format!("{module} fnc id(int foo): int {{ return foo; }}
        pub fnc main(): int {{ return foo.bar.f() + id(0); }}")), 42);
}

#[test]
fn malformed_modules_and_private_calls_are_rejected() {
    let f = "pub fnc f(): int { return 1; }";
    let main = "pub fnc main(): int { return 42; }";
    for (source, code) in [
        (format!("define module a.b.c.d.e.f.g.h.i {{ {f} }} {main}"), "E_SOURCE_LIMIT"),
        (format!("define module a.b {{ {f} }} define module a.b as end {main}"), "E_DUPLICATE"),
        (format!("define module a.b {{ {f} {f} }} {main}"), "E_DUPLICATE"),
        (format!("define module a.b as {f} }} {main}"), "E_SYNTAX"),
        (format!("define module a.b {{ {f} end {main}"), "E_SYNTAX"),
        (format!("define module a.b as {{ {f} }} end {main}"), "E_SYNTAX"),
        (format!("define module a.b {f} end {main}"), "E_SYNTAX"),
        (format!("define module a. {{ {f} }} {main}"), "E_SYNTAX"),
        (format!("define module a.end {{ {f} }} {main}"), "E_RESERVED"),
        (format!("define module class {{ {f} }} {main}"), "E_RESERVED"),
        (format!("define module match.a {{ {f} }} {main}"), "E_RESERVED"),
        (format!("define module a.unless {{ {f} }} {main}"), "E_RESERVED"),
        (format!("define module a {{ {f} }} fnc __atto_module_0_0(): int {{ return 2; }} {main}"), "E_RESERVED"),
        ("define module a.b { fnc f(): int { return 1; } } pub fnc main(): int { return a.b.f(); }".into(), "E_PRIVATE"),
        (format!("define module a.b {{ {f} }} pub fnc main(): int {{ return a.b.g(); }}"), "E_UNBOUND"),
    ] {
        rejected(&source, code);
    }
    assert!(compile(&format!("define module a.b {{ {f} }} pub fnc main(): int {{ return f(); }}")).is_err());
}
