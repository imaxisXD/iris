//! Keeps the record whole as Iris grows: reads Iris's own code and fails when something new can go
//! wrong without the record (`record.rs`) hearing of it, or when text could get into it.
//!
//! What it asks of new code:
//! - **An error thrown away** (`let _ =`, `.ok();`, `unwrap_or_default()`, `Err(_) =>`, `let Ok(…) = … else`,
//!   Swift's `try?` and `catch {}`) has
//!   `// dropped: <why that's fine>` on its line, or is recorded instead (`record::unexpected`).
//!   What was there before this check is counted per file in `record_check.txt`; only more fails.
//! - **A failure people see** (red words, a phase that's `Failed`, a message made with
//!   `Told::already()`) has `// told: <what wrote it down>` on its line or the one above, or writes
//!   its line right there.
//! - **Every line and every reason in the record** is one that Iris really writes.
//! - **No kind of line can hold text.**
//!
//! After removing old ones, or moving a file: `IRIS_RECORD_CHECK=write cargo test record_check`
//! writes the counts anew. Never do that to get a new one through: say why, or record it.

use std::collections::BTreeMap;
use std::path::Path;

/// A source file: its name from the repo's top, and what's in it.
struct Source {
    name: String,
    text: String,
}

/// What a file is counted for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Kind {
    Dropped,
    Red,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Dropped => "dropped",
            Kind::Red => "red",
        }
    }
}

type Counts = BTreeMap<(String, &'static str), usize>;

/// The file without its tests, which stand last in it.
fn without_tests(text: &str) -> &str {
    let end = text.match_indices("#[cfg(test)]").map(|(i, _)| i).find(|i| {
        let after = text[*i..].lines().skip(1).find(|l| !l.trim_start().starts_with("#[")).unwrap_or("");
        after.trim_start().trim_start_matches("pub(crate) ").starts_with("mod ") && after.contains('{')
    });
    &text[..end.unwrap_or(text.len())]
}

/// The lines of code with their numbers, and whether `mark` stands on each or alone just above it.
fn code<'a>(text: &'a str, mark: &'a str) -> impl Iterator<Item = (usize, &'a str, bool)> {
    let mut above = false;
    without_tests(text).lines().enumerate().filter_map(move |(i, line)| {
        let explained = line.split_once(mark).is_some_and(|(_, why)| why.trim().len() > 3);
        if line.trim_start().starts_with("//") {
            above = explained;
            return None;
        }
        let ok = explained || std::mem::take(&mut above);
        Some((i + 1, line.split("//").next().unwrap_or(line), ok))
    })
}

/// Throws an error away. Asking a window that may be gone (`update`) isn't one: every task does it.
fn drops(line: &str, swift: bool) -> bool {
    if swift {
        // `Entry?` isn't one.
        let tries = line.match_indices("try?").any(|(i, _)| !line[..i].ends_with(char::is_alphanumeric));
        return tries || line.replace(' ', "").contains("catch{}");
    }
    let l = line.trim();
    let window = [".update(", ".update_in(", "update_window(", "cx.update"].iter().any(|u| l.contains(u));
    l.starts_with("let _ =") && !window && l != "let _ = cx;" || l.ends_with(".ok();") && !window || l.contains("unwrap_or_default()")
        || l.contains("Err(_) =>") || l.starts_with("let Ok(") && l.contains(" else {") && !window
}

/// Sets something that people see as failed: `phase = Phase::Failed(…)`, never a look at whether it is.
fn fails(line: &str) -> bool {
    ["Phase::Failed", "Engine::Failed"].iter().any(|f| {
        line.match_indices(f).any(|(i, _)| {
            let before = line[..i].trim_end_matches(|c: char| c.is_alphanumeric() || c == '_' || c == ':').trim_end();
            before.ends_with("=>") || before.ends_with('=') && !before.ends_with("==") && !before.ends_with("!=")
        })
    })
}

/// How many unexplained ones a file has, and where.
fn found(s: &Source) -> BTreeMap<Kind, Vec<usize>> {
    let swift = s.name.ends_with(".swift");
    let mut out = BTreeMap::<Kind, Vec<usize>>::new();
    for (at, line, ok) in code(&s.text, "// dropped:") {
        if !ok && drops(line, swift) {
            out.entry(Kind::Dropped).or_default().push(at);
        }
    }
    for (at, line, ok) in code(&s.text, "// told:") {
        if !swift && !ok && line.contains("RED_TEXT") {
            out.entry(Kind::Red).or_default().push(at);
        }
    }
    out
}

/// What's wrong with `sources`, `before` having been there already.
fn problems(sources: &[Source], before: &Counts) -> Vec<String> {
    let mut out = vec![];
    for s in sources {
        for (kind, lines) in found(s) {
            let had = before.get(&(s.name.clone(), kind.word())).copied().unwrap_or(0);
            if lines.len() > had {
                let what = match kind {
                    Kind::Dropped => "throws an error away: record it (`record::unexpected`), or say why not with `// dropped: <why>`",
                    Kind::Red => "says in red that something is wrong: say what wrote it down with `// told: <what>`",
                };
                out.push(format!("{}: {} of these, {had} before. A new one {what}. Lines {lines:?}", s.name, lines.len()));
            }
        }
        for (at, line, ok) in code(&s.text, "// told:") {
            if !ok && s.name != "gpui/src/record.rs" && (line.contains("Told::already()") || fails(line)) {
                out.push(format!("{}:{at}: a failure people see, and nothing says what wrote it down (`// told: <what>`)", s.name));
            }
        }
    }
    out.extend(record_problems(sources));
    out
}

/// The kinds of line and their reasons: each is used by Iris, and none can hold text.
fn record_problems(sources: &[Source]) -> Vec<String> {
    let Some(record) = sources.iter().find(|s| s.name == "gpui/src/record.rs") else { return vec!["record.rs isn't there".into()] };
    let to = record.text.find("// MARK: - Keeping them").unwrap_or(record.text.len());
    let lists = &record.text[..to];
    let mut out = vec![];
    // Only kinds listed here, numbers, and the names whose shape `record.rs` checks: a new kind of
    // name, or somebody else's type, can't come in unseen.
    let listed: Vec<String> = lists.split("pub enum ").skip(1).map(|e| e.chars().take_while(|c| c.is_alphanumeric()).collect()).collect();
    let may_hold = |t: &str| listed.iter().any(|l| l == t) || ["Option", "Spot", "Part", "AppName", "Version", "Model"].contains(&t);
    // Not where they're put into words or sorted, drawn or made up: only where they're written.
    let sorting = lists.find("pub fn is_trouble").map_or("", |i| &lists[i..]);
    let used: String = sources.iter().filter(|s| s.name.ends_with(".rs") && !["report", "record_check", "scenes", "mock", "components", "driven"].iter().any(|n| s.name == format!("gpui/src/{n}.rs")))
        .flat_map(|s| without_tests(&s.text).replace(sorting, "").lines().map(|l| l.split("//").next().unwrap_or(l).to_string() + "\n").collect::<Vec<_>>())
        .collect();
    let mut rest = lists;
    while let Some(i) = rest.find("pub enum ") {
        rest = &rest[i + "pub enum ".len()..];
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric()).collect();
        let body = &rest[rest.find('{').unwrap_or(0) + 1..rest.find("\n}").unwrap_or(rest.len())];
        for line in body.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("//") && !l.starts_with("#[")) {
            let line = line.split("//").next().unwrap_or(line).trim();
            let variant: String = line.chars().take_while(|c| c.is_alphanumeric()).collect();
            let types = line[variant.len()..].split(|c: char| !c.is_alphanumeric() && c != '_');
            for t in types.filter(|t| t.starts_with(char::is_uppercase) && !may_hold(t) || ["str", "char", "u8"].contains(t)) {
                out.push(format!("record.rs: {name}::{variant} can hold text ({t})"));
            }
            if !variant.is_empty() && !uses(&used, &name, &variant) {
                out.push(format!("record.rs: nothing in Iris ever writes {name}::{variant}"));
            }
        }
    }
    out
}

fn uses(code: &str, name: &str, variant: &str) -> bool {
    let path = format!("{name}::{variant}");
    code.match_indices(&path).any(|(i, _)| !code[i + path.len()..].starts_with(|c: char| c.is_alphanumeric()))
}

fn read(root: &Path) -> Vec<Source> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<Source>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let path = e.unwrap().path();
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_symlink() {
                // The helper's package has the shared folders by link.
            } else if path.is_dir() {
                walk(&path, root, out);
            } else if (file.ends_with(".rs") || file.ends_with(".swift")) && !file.contains("Eval") && file != "record_check.rs" && file != "property_tests.rs" {
                let name = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                out.push(Source { name, text: std::fs::read_to_string(&path).unwrap() });
            }
        }
    }
    let mut out = vec![];
    for dir in ["gpui/src", "gpui/brain/Sources", "Sources/IrisCore", "Sources/IrisEngine", "Sources/IrisLlama", "Sources/IrisSpelling"] {
        walk(&root.join(dir), root, &mut out);
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn counts(text: &str) -> Counts {
    text.lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
        let mut words = l.split_whitespace();
        let (n, kind, name) = (words.next()?.parse().ok()?, words.next()?, words.next()?);
        Some(((name.to_string(), if kind == "red" { "red" } else { "dropped" }), n))
    }).collect()
}

#[test]
fn nothing_new_can_fail_without_the_record_hearing_of_it() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let sources = read(root);
    let file = root.join("gpui/src/record_check.txt");
    if std::env::var("IRIS_RECORD_CHECK").as_deref() == Ok("write") {
        let mut text = String::from("# What was there before record_check.rs: how many, what, where. Only ever goes down.\n");
        for s in &sources {
            for (kind, lines) in found(s) {
                text += &format!("{} {} {}\n", lines.len(), kind.word(), s.name);
            }
        }
        std::fs::write(&file, text).unwrap();
    }
    let wrong = problems(&sources, &counts(&std::fs::read_to_string(&file).unwrap()));
    assert!(wrong.is_empty(), "\n{}\n(record_check.rs says what to do)", wrong.join("\n"));
}

/// The check itself: each thing it's there for, planted, turns it red.
#[test]
fn a_planted_fault_is_found() {
    const RECORD: &str = "// MARK: - The lists of reasons\npub enum Why {\n    /// Words.\n    Full,\n}\npub enum Line {\n    Lost { why: Why },\n}\n    pub fn is_trouble() { Line::Lost }\n// MARK: - Keeping them\n";
    const GOOD: &str = "fn save() {\n    say(Line::Lost { why: Why::Full });\n    write().ok(); // dropped: it's tried again\n    let _ = this.update(cx, |_, _| {});\n}\n";
    let check = |record: &str, code: &str, swift: &str| {
        problems(&[
            Source { name: "gpui/src/record.rs".into(), text: record.into() },
            Source { name: "gpui/src/new.rs".into(), text: code.into() },
            Source { name: "Sources/IrisCore/New.swift".into(), text: swift.into() },
        ], &counts("# before\n1 dropped gpui/src/new.rs\n"))
    };
    assert_eq!(check(RECORD, GOOD, "let a = 1"), Vec::<String>::new());
    let one_more = |line: &str| check(RECORD, &format!("{GOOD}fn new() {{\n    {line}\n}}\n#[cfg(test)]\nmod tests {{\n    let _ = 1;\n}}\n"), "");
    // One was there before; the second is new.
    assert!(one_more("let _ = first();").is_empty());
    for dropped in ["let _ = first();\n    let _ = fetch();", "let _ = first();\n    fetch().ok();", "let _ = first();\n    let t = read().unwrap_or_default();", "let _ = first();\n    fetch().ok(); // dropped:"] {
        assert_eq!(one_more(dropped).len(), 1, "{dropped}");
    }
    for shown in ["words(hue::RED_TEXT)", "toast(Told::already())", "self.phase = Phase::Failed(note);", "s.phase = InstallPhase::Failed { message };", "b.engine = crate::brain::Engine::Failed { model };"] {
        assert_eq!(one_more(shown).len(), 1, "{shown}");
        assert!(one_more(&format!("{shown} // told: save()")).is_empty(), "{shown}");
        assert!(one_more(&format!("// told: save()\n    {shown}")).is_empty(), "{shown}");
    }
    assert!(one_more("if let Phase::Failed(f) = &self.phase {}").is_empty());
    assert_eq!(check(RECORD, GOOD, "let a = try? read()").len(), 1);
    assert_eq!(check(RECORD, GOOD, "let a: Entry? = nil").len(), 0);
    assert_eq!(check(RECORD, GOOD, "do { try read() } catch { }").len(), 1);
    for dropped in ["Err(_) => {}", "let Ok(t) = read() else { return };"] {
        assert_eq!(one_more(&format!("let _ = first();\n    {dropped}")).len(), 1, "{dropped}");
    }
    // A reason nobody gives, a line nobody writes, and a place for text.
    assert_eq!(check(&RECORD.replace("Full,\n", "Full,\n    Broken,\n"), GOOD, "").len(), 1);
    assert_eq!(check(RECORD, &GOOD.replace("say(Line::Lost { why: Why::Full });", "Why::Full;"), "").len(), 1);
    for text in ["String", "SharedString", "Option<OsStr>", "[u8; 40]", "&'static str", "Note", "crate::flow::Words"] {
        assert_eq!(check(&RECORD.replace("why: Why }", &format!("why: Why, words: {text} }}")), GOOD, "").len(), 1, "{text}");
    }
    assert_eq!(check(&RECORD.replace("why: Why }", "why: Why, ms: Option<u32> }"), GOOD, "").len(), 0);
    // Named only in a comment, or only in a made-up picture, isn't written by Iris.
    let comment = GOOD.replace("say(Line::Lost { why: Why::Full });", "Why::Full; // Line::Lost");
    assert_eq!(check(RECORD, &comment, "").len(), 1);
}
