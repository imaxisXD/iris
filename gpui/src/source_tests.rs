use super::{finds, over_source, renumbered};

/// "NO": nothing is pasted.
fn into(copy: &str, was: &str, now: &str) -> String {
    over_source(copy, was, now).unwrap_or_else(|| "NO".into())
}

#[test]
fn words_put_in_before_a_changed_one_stay() {
    assert_eq!(into("Send it", "Send it", "Do not send it"), "Do not send it");
    assert_eq!(into("Send it", "Send it", "Please send it"), "Please send it");
    assert_eq!(into("i saw teh cat", "i saw teh cat", "Yesterday I saw the cat"), "Yesterday I saw the cat");
    assert_eq!(into("- **i** saw teh cat\n- two", "- i saw teh cat\n- two", "- Yesterday I saw the cat\n- two"), "- Yesterday **I** saw the cat\n- two");
}

#[test]
fn what_comes_beside_marked_words_stays_out_of_their_marks() {
    assert_eq!(into("See [[Project]]", "See Project", "See Project."), "See [[Project]].");
    assert_eq!(into("See [site](https://x.co)", "See site", "See site."), "See [site](https://x.co).");
    assert_eq!(into("a **big** cat", "a big cat", "a big, cat"), "a **big**, cat");
    assert_eq!(into("a **big** cat", "a big cat", "a (big) cat"), "a (**big**) cat");
    assert_eq!(into("a ***big*** cat", "a big cat", "a big very cat"), "a ***big*** very cat");
    assert_eq!(into("**Sam** did it", "Sam did it", "Yes, Sam did it"), "Yes, **Sam** did it");
    assert_eq!(into("- [ ] **ask** Sam", "ask Sam", "Please ask Sam"), "- [ ] Please **ask** Sam");
    // Another word is still the marks' own, and so are its letters.
    assert_eq!(into("a **bg** _cat_", "a bg cat", "a big cats!"), "a **big** _cats_!");
}

#[test]
fn a_links_address_is_never_changed() {
    assert_eq!(into("See [[Projct]] now", "See Projct now", "See Project now"), "NO");
    assert_eq!(into("teh [[Projct|plan]] now", "teh plan now", "the plans now"), "the [[Projct|plans]] now");
    // The same with the line it's in drawn as it's written, the cursor being there.
    assert_eq!(into("See [[Projct]] now", "See [[Projct]] now", "See [[Project]] now"), "NO");
    assert_eq!(into("teh [a](http://teh.co)", "teh [a](http://teh.co)", "the [a](http://the.co)"), "NO");
    assert_eq!(into("teh [[Projct]]", "teh [[Projct]]", "the [[Projct]]."), "the [[Projct]].");
    assert_eq!(into("teh [[Old]] one", "teh Old one", "the one"), "NO");
}

#[test]
fn only_whole_lines_are_the_place() {
    assert_eq!(into("teh catfish\n    teh cat", "    teh cat", "    the cat"), "teh catfish\n    the cat");
    // They wrote on.
    assert_eq!(into("I saw teh caterpillar", "I saw teh cat", "I saw the cat."), "NO");
    assert_eq!(into("I saw teh cat and more", "I saw teh cat", "I saw the cat."), "NO");
    assert_eq!(into("so I saw teh cat", "I saw teh cat", "I saw the cat."), "NO");
    // In two places, indented or not: nobody knows which.
    assert_eq!(into("teh cat\n    teh cat\nmore", "teh cat", "the cat"), "NO");
    assert_eq!(into("teh cat\n\n- teh cat\nmore", "teh cat", "the cat"), "NO");
    assert!(finds("one\nteh **cat**\n", "teh cat") && !finds("one\nteh cats", "teh cat"));
}

#[test]
fn lines_never_run_together() {
    assert_eq!(into("one \n\ntwo", "one \ntwo", "one\ntwo"), "one\n\ntwo");
    assert_eq!(into("one \n\ntwo", "one \u{200B}\ntwo", "one\ntwo"), "one\n\ntwo");
    assert_eq!(into("teh\n\nteh", "teh\n\nteh", "the\n\nthe"), "the\n\nthe");
    assert_eq!(into("**teh**\n\n\n- teh", "teh\nteh", "the\nthe"), "**the**\n\n\n- the");
    // Three empty lines made one, as Fix does. Lines put together, and cut in two.
    assert_eq!(into("teh one\n\n\n\n**two**", "teh one\n\n\n\ntwo", "the one\n\ntwo"), "the one\n\n**two**");
    assert_eq!(into("one\ntwo **b**", "one\ntwo b", "one two b"), "one two **b**");
    assert_eq!(into("one two **b**", "one two b", "one\ntwo b"), "one\ntwo **b**");
    assert_eq!(into("one two\nthree **four**", "one two\nthree four", "one five\n\nsix four"), "one five\n\nsix **four**");
    // Not when that would take a list's sign into the line, or cut bold in two.
    assert_eq!(into("one\n- two", "one\ntwo", "one two"), "NO");
    assert_eq!(into("a **one two**", "a one two", "a one\n\ntwo"), "NO");
    assert_eq!(into("- one\n- teh\n- two", "one\nteh\ntwo", "one\ntwo"), "NO");
}

#[test]
fn a_word_that_goes_takes_one_space() {
    assert_eq!(into("x **b c** d", "x b c d", "x c d"), "x **c** d");
    assert_eq!(into("x **b c** d", "x b c d", "x b d"), "x **b** d");
    assert_eq!(into("a **very** big one", "a very big one", "a big one"), "NO");
    assert_eq!(into("teh teh  cat", "teh teh  cat", "the  cat"), "the  cat");
}

#[test]
fn an_answer_goes_into_the_editors_own_text() {
    // Empty lines, a list and a heading, however they were read.
    assert_eq!(into("i saw teh cat\r\n\r\n\r\nand left", "i saw teh cat\nand left", "I saw the cat\nand left"), "I saw the cat\n\n\nand left");
    assert_eq!(into("# Title\n\n- teh one\n- two\n", "\u{200B}\n\u{FFFC}\n# Title\n\u{200B}\n-\n\u{200B} \nteh one\n- two", "\u{200B}\n\u{FFFC}\n# Title\n\u{200B}\n-\n\u{200B} \nthe one\n- two"), "# Title\n\n- the one\n- two\n");
    // What isn't drawn stays: bold, addresses, a task's box, a picture.
    let md = "saw teh **big** [report](https://x.co/a_(b)) and [[Notes|my notes]]\n\n- [ ] one tsk\n\n![[cat.png]]\n> a qoute";
    assert_eq!(into(md, "saw teh big report and my notes\n\n one tsk\n\n> a qoute", "Saw the big report and my notes\n\n one task\n\n> a quote"),
        md.replace("saw teh", "Saw the").replace("tsk", "task").replace("qoute", "quote"));
    // A word that's in the address too is changed where it's read.
    assert_eq!(into("[teh](http://teh.co) end", "teh end", "the end"), "[the](http://teh.co) end");
    // Private marks some editors keep in their text.
    assert_eq!(into("\u{E506}teh one", "teh one", "the one"), "\u{E506}the one");
}

#[test]
fn what_wasnt_drawn_of_a_long_note_stays() {
    let note: String = (1..=600).map(|i| format!("Line {i} of teh note.\n")).collect();
    let near = |a: usize, b: usize| (a..=b).map(|i| format!("Line {i} of teh note.")).collect::<Vec<_>>().join("\n");
    for (a, b) in [(1, 40), (300, 340)] {
        let out = into(&note, &near(a, b), &near(a, b).replace("teh", "the"));
        assert_eq!(out.lines().count(), 600);
        assert_eq!(out.matches("of the note").count(), b - a + 1);
        assert_eq!(out.replace("of the", "of teh"), note);
    }
    assert_eq!(into("teh end\nteh end\nmore", "teh end", "the end"), "NO");
    assert_eq!(into("something else", "teh end", "the end"), "NO");
}

#[test]
fn an_answer_never_goes_over_what_wasnt_read() {
    // Too much of a change to go inside. Nothing hidden: it takes the text's place, and the last line's end stays.
    let was = "one two\nthree four";
    assert_eq!(into("one two\r\nthree four\r\n", was, "one two three four"), "one two three four\n");
    for copy in ["one two\nthree %%a **note**%% five", "one two\n[three](https://x.co) five", "one two\nthree four five"] {
        assert_eq!(into(copy, was, "one two three four"), "NO", "{copy}");
    }
}

/// Lines a note may have, and how the editor draws them.
#[test]
fn most_real_notes_take_a_fix() {
    let notes: &[(&str, &str, &str)] = &[
        ("headings", "# Plan\n\nteh start\n\n## Second\n\ntext\n\n### Third\n\n#### Fourth\nend", "Plan\n\nteh start\n\nSecond\n\ntext\n\nThird\n\nFourth\nend"),
        ("headings drawn whole", "## Second\n\nteh text", "## Second\n\nteh text"),
        ("properties", "---\ntitle: My note\ntags: [a, b]\n---\n\n## Day\n\nteh text", "Day\n\nteh text"),
        ("a line across", "teh one\n\n---\n\ntwo\n\n***\n\nthree", "teh one\n\ntwo\n\nthree"),
        ("code", "see teh code:\n\n```rust\nlet a = b * c;\n```\n\nand end", "see teh code:\n\nlet a = b * c;\n\nand end"),
        ("code with its language", "see teh code:\n\n```rust\nlet a = 1;\n```\n\nand end", "see teh code:\n\nrust\nlet a = 1;\n\nand end"),
        ("a table", "teh table\n\n| Name | Size |\n|------|:----:|\n| one | 2 |\n\nend", "teh table\n\nName\nSize\none\n2\n\nend"),
        ("tasks in lists", "- [ ] teh first\n    - [x] done **now**\n        1. deep\n- last", "teh first\ndone now\ndeep\nlast"),
        ("quotes in quotes", "> teh one\n>> two\n> > three", "teh one\ntwo\nthree"),
        ("a callout", "> [!warning]- Mind teh gap\n> and more\n\nend", "Mind teh gap\nand more\n\nend"),
        ("tags", "#work #to-do teh rest", "#work #to-do teh rest"),
        ("footnotes", "teh word[^1] here\n\n[^1]: the note", "teh word1 here\n\n1: the note"),
        ("footnotes drawn whole", "teh word[^1] here\n\n[^1]: the note", "teh word[^1] here\n\n[^1]: the note"),
        ("a comment", "teh word %%not this%% here\n\n%%\nnor this\n%%\nend", "teh word here\n\nend"),
        ("a comment drawn whole", "teh word %%not this%% here", "teh word %%not this%% here"),
        ("mathematics", "teh sum $a+b$ is\n\n$$\nx^2\n$$\nend", "teh sum is\n\nend"),
        ("money", "it costs $5 or $6 in teh shop", "it costs $5 or $6 in teh shop"),
        ("marks", "==teh== ~~old~~ `code` *a* __b__ ***c*** \\*d", "teh old code a b c *d"),
        ("html", "teh <u>big</u> one<br>\nend <!-- no -->", "teh big one\nend"),
        ("links and pictures", "![[a.png]]\nteh [one](b.md) and [[c#d|e]] <https://x.co>\n![f](g.png)", "teh one and e"),
        ("numbers", "3. teh one\n4. two\n\n2024) no", "teh one\ntwo\n\n2024) no"),
        ("names_with_lines", "teh my_file_name and 2*3*4", "teh my_file_name and 2*3*4"),
    ];
    let mut refused = vec![];
    for (name, copy, was) in notes {
        let now = was.replacen("teh", "the", 1);
        match over_source(copy, was, &now) {
            Some(out) => assert_eq!(out, copy.replacen("teh", "the", 1), "{name}"),
            None => refused.push(*name),
        }
    }
    assert_eq!(refused, [] as [&str; 0]);
}

/// What the real Obsidian drew of each note, as Iris read it (Obsidian on Windows, 2026-12-29), and
/// the answer a model gives: one word fixed, and no more than one empty line anywhere.
#[test]
fn most_real_notes_take_a_fix_as_obsidian_draws_them() {
    let notes: &[(&str, &str, &str)] = &[
        ("a day", "\n# Tuesday\n\n#daily\n\n## Morning\n\nI saw teh report from [[Sam]] and it is **mostly** fine.\n\n- [ ] send it to [the team](https://example.com/a)\n- [x] call the bank\n\n## Evening\n\n> [!note] Remember\n> buy milk\n\n---\n\nThat is all.", "\nTuesday\n\n#daily\n\nMorning\n\nI saw teh report from Sam and it is mostly fine.\n\n send it to the team\n call the bank\n\nEvening\n\nRemember\nbuy milk\n\n\n\nThat is all."),
        ("a meeting", "# Meeting about teh launch\n\n**When:** Monday\n**Who:** Ana, Raj\n\n## Agenda\n\n1. Budget\n2. Dates\n    - spring\n    - autumn\n\n## Notes\n\nWe agreed on *spring*. See [[Launch plan#Dates|the plan]].\n\n| Task | Who |\n| --- | --- |\n| Text | Ana |\n| Film | Raj |\n\nDone at 5.", "Meeting about teh launch\n\nWhen: Monday\nWho: Ana, Raj\n\nAgenda\n\n1. Budget\n2. Dates\n    - spring\n    - autumn\n\nNotes\n\nWe agreed on spring. See the plan.\n\nTaskWho\nTextAna\nFilmRaj\n\nDone at 5."),
        ("a how-to", "## Setup\n\nFirst run teh script:\n\n```bash\nnpm install\nnpm run build\n```\n\nThen open `index.html`. It costs $5.\n\n### Problems\n\nAsk me[^1].\n\n[^1]: Or write to me.", "Setup\n\nFirst run teh script:\n\nShell\nnpm install\nnpm run build\n\nThen open index.html. It costs $5.\n\nProblems\n\nAsk me1.\n\n1 Or write to me."),
        ("lines across", "teh one\n\n---\n\ntwo\n\n***\n\nthree", "teh one\n\n\n\ntwo\n\n\n\nthree"),
        ("code", "see teh code:\n\n```rust\nlet a = b * c;\n```\n\nand end", "see teh code:\n\nRust\nlet a = b * c;\n\nand end"),
        ("a table", "teh table\n\n| Name | Size |\n|------|:----:|\n| one | 2 |\n\nend", "teh table\n\nNameSize\none2\n\nend"),
        ("tasks in lists", "- [ ] teh first\n    - [x] done **now**\n        1. deep\n- last", " teh first\n     done now\n        1. deep\n- last"),
        ("quotes in quotes", "> teh one\n>> two\n> > three", "> teh one\n>> two\n> > three"),
        ("a folded callout", "> [!warning]- Mind teh gap\n> and more\n\nend", "Mind teh gap\n\nend"),
        ("tags", "#work #to-do teh rest", "#work #to-do teh rest"),
        ("footnotes", "teh word[^1] here\n\n[^1]: the note", "teh word1 here\n\n1 the note"),
        ("comments", "teh word %%not this%% here\n\n%%\nnor this\n%%\nend", "teh word %%not this%% here\n\n%%\nnor this\n%%\nend"),
        ("mathematics", "teh sum $a+b$ is\n\n$$\nx^2\n$$\nend", "teh sum 𝑎 +𝑏 is\n\n𝑥2\nend"),
        ("money", "it costs $5 or $6 in teh shop", "it costs $5 or $6 in teh shop"),
        ("marks", "==teh== ~~old~~ `code` *a* __b__ ***c*** \\*d", "teh old code a b c \\*d"),
        ("html", "teh <u>big</u> one<br>\nend <!-- no -->", "teh big one\n\nend <!-- no -->"),
        ("numbers", "3. teh one\n4. two\n\n2024) no", "3. teh one\n4. two\n\n2024) no"),
        ("names with lines", "teh my_file_name and 2*3*4", "teh my_file_name and 234"),
    ];
    let mut refused = vec![];
    for (name, copy, was) in notes {
        let now = was.replacen("teh", "the", 1);
        let mut short = now.clone();
        while short.contains("\n\n\n") {
            short = short.replace("\n\n\n", "\n\n");
        }
        for now in [now, short] {
            match over_source(copy, was, &now) {
                Some(out) => assert_eq!(out, copy.replacen("teh", "the", 1), "{name}"),
                None => refused.push(*name),
            }
        }
    }
    // Drawn with letters of its own ("𝑎"), which are nowhere in the note.
    assert_eq!(refused, ["mathematics"; 2]);
}

#[test]
fn what_is_drawn_and_not_in_the_note_stays_out_of_it() {
    let code = "teh code:\n\n```bash\nnpm install\n```\n\nend";
    let drawn = "teh code:\n\nShell\nnpm install\n\nend";
    assert_eq!(over_source(code, drawn, "the code:\n\nShell\nnpm install\n\nend").unwrap(), code.replace("teh", "the"));
    assert_eq!(over_source(code, drawn, "the code:\n\nIn a shell\nnpm install\n\nend"), None);
    assert_eq!(over_source(code, drawn, "the code:\n\nnpm install\n\nend"), None);
    // A table's cells with nothing between them, also when the answer tells them apart.
    let table = "teh table\n\n| Task | Who |\n| --- | --- |\n| Text | Ana |\n\nend";
    let drawn = "teh table\n\nTaskWho\nTextAna\n\nend";
    for now in ["the table\n\nTaskWho\nTextAna\n\nend", "the table\n\nTask Who\nText Ana\n\nend"] {
        assert_eq!(over_source(table, drawn, now).unwrap(), table.replace("teh", "the"));
    }
    for now in ["the table\n\nTaskWho\nTextAnna\n\nend", "the table\n\nTasks Who\nTextAna\n\nend", "the table\n\nend"] {
        assert_eq!(over_source(table, drawn, now), None, "{now}");
    }
    // The line over a piece of code is no label of it when it's in the note.
    let said = "see teh code:\n\n```rust\nlet a = 1;\n```";
    assert_eq!(over_source(said, "see teh code:\n\nlet a = 1;", "see the code:\n\nlet a = 1;").unwrap(), said.replace("teh", "the"));
    let callout = "> [!note]\n> teh words";
    assert_eq!(over_source(callout, "Note\nteh words", "Note\nthe words").unwrap(), "> [!note]\n> the words");
}

/// A word with the marks round it, as it's written and as it's drawn.
struct Note {
    copy: String,
    drawn: String,
}

const WORDS: [&str; 24] = ["i", "teh", "cat", "saw", "Sam", "it's", "big", "and", "don't", "report", "naïve", "घर", "Straße", "2024", "a", "the", "to", "send", "x-ray", "e.g.", "(so)", "👋", "no,", "end."];

fn note(rng: &mut fastrand::Rng) -> Note {
    let (mut copy, mut drawn) = (String::new(), String::new());
    for line in 0..rng.usize(1..6) {
        if line > 0 {
            let breaks = "\n".repeat(rng.usize(1..4));
            copy += &breaks;
            drawn += &breaks;
        }
        copy += ["", "", "", "- ", "- [ ] ", "## ", "> ", "1. ", "  - "][rng.usize(0..9)];
        let mut words = rng.usize(1..7);
        let mut first = true;
        while words > 0 {
            let run = rng.usize(1..=words.min(3));
            words -= run;
            let said = (0..run).map(|_| WORDS[rng.usize(0..WORDS.len())]).collect::<Vec<_>>().join(" ");
            let (open, close) = [("", ""), ("", ""), ("", ""), ("**", "**"), ("*", "*"), ("==", "=="), ("[", "](https://teh.co/a_b)"), ("[[Teh cat|", "]]"), ("***", "***")][rng.usize(0..9)];
            if !first {
                copy.push(' ');
                drawn.push(' ');
            }
            first = false;
            copy += &format!("{open}{said}{close}");
            drawn += &said;
        }
    }
    Note { copy, drawn }
}

/// An answer a model might give: words changed, put in, taken out, signs added, lines cut and joined.
fn answer(drawn: &str, rng: &mut fastrand::Rng) -> String {
    let mut out = String::new();
    for (i, line) in drawn.split('\n').enumerate() {
        if i > 0 {
            match rng.usize(0..30) {
                0 => out.push_str("\n\n"),
                1 if out.ends_with('\n') => {}
                2 if !out.ends_with('\n') && !line.is_empty() => out.push(' '),
                _ => out.push('\n'),
            }
        }
        let mut words: Vec<String> = line.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect();
        for _ in 0..rng.usize(0..4) {
            if words.is_empty() {
                break;
            }
            let at = rng.usize(0..words.len());
            match rng.usize(0..7) {
                0 => words.insert(at, WORDS[rng.usize(0..WORDS.len())].into()),
                1 if words.len() > 1 => { words.remove(at); }
                2 => words[at].push_str([",", ".", "?!", "s", "'s"][rng.usize(0..5)]),
                3 => words[at].insert_str(0, ["(", "“", "re"][rng.usize(0..3)]),
                4 => words.push(WORDS[rng.usize(0..WORDS.len())].into()),
                _ => words[at] = WORDS[rng.usize(0..WORDS.len())].into(),
            }
        }
        out += &words.join(" ");
    }
    out
}

/// What the editor draws of a made-up note, worked out another way than the code does.
fn drawn_of(copy: &str) -> String {
    let lines = copy.split('\n').map(|line| {
        let mut l = line.trim_start();
        for sign in ["- [ ] ", "- ", "## ", "> ", "1. "] {
            if let Some(rest) = l.strip_prefix(sign) {
                l = rest;
                break;
            }
        }
        let mut l = l.replace("**", "").replace("==", "").replace('*', "").replace("](https://teh.co/a_b)", "").replace("[[Teh cat|", "").replace("]]", "");
        l.retain(|c| c != '[');
        l
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// The marks alone, with a dot where there are words.
fn bones(copy: &str) -> String {
    let mut out = String::new();
    let mut rest = copy.replace("](https://teh.co/a_b)", "\u{1}").replace("[[Teh cat|", "\u{2}").replace("]]", "\u{3}").replace("- [ ] ", "\u{4}").replace("- ", "\u{5}").replace("## ", "\u{6}").replace("> ", "\u{7}").replace("1. ", "\u{8}");
    rest.retain(|c| c < '\u{9}' || "*=[".contains(c) || !c.is_whitespace());
    for c in rest.chars() {
        if c < '\u{9}' || "*=[".contains(c) {
            out.push(c);
        } else if !out.ends_with('.') {
            out.push('.');
        }
    }
    out.retain(|c| c != '.');
    out
}

#[test]
fn made_up_notes_say_the_answer_and_keep_their_marks() {
    let mut rng = fastrand::Rng::with_seed(0x0172_0002);
    let (mut went_in, mut tried) = (0, 0);
    for round in 0..20_000 {
        let n = note(&mut rng);
        assert_eq!(drawn_of(&n.copy), n.drawn, "the test's own two ways");
        let now = answer(&n.drawn, &mut rng);
        if now.trim().is_empty() {
            continue;
        }
        // Lines before and after that weren't drawn.
        let (head, tail) = [("", ""), ("## Above\nnot **drawn**\n", "\n- nor this\n")][round % 2];
        let copy = format!("{head}{}{tail}", n.copy);
        tried += 1;
        let Some(out) = over_source(&copy, &n.drawn, &now) else { continue };
        went_in += 1;
        let about = || format!("\n{copy:?}\nread {:?}\nanswer {now:?}\ngave {out:?}", n.drawn);
        let mine = out.strip_prefix(head).and_then(|o| o.strip_suffix(tail)).unwrap_or_else(|| panic!("what's round it changed{}", about()));
        // An answer that writes a sign of its own is drawn otherwise, which this simple drawing can't follow.
        assert_eq!(drawn_of(mine).trim(), now.trim(), "{}", about());
        if !n.copy.contains("  - ") {
            assert_eq!(bones(mine), bones(&n.copy), "{}", about());
        }
        assert!(!mine.contains("[](") && !mine.contains("|]]"), "a link without words{}", about());
        for word in mine.split("**").chain(mine.split("==")) {
            assert!(!mine.contains("****") && !mine.contains("===="), "{word}{}", about());
        }
    }
    println!("{went_in} of {tried} went in");
    // Two in nine pieces are links here, often of one word, and an answer without that word isn't pasted.
    assert!(went_in * 100 > tried * 68, "only {went_in} of {tried}");
}

#[test]
fn a_very_long_note_doesnt_keep_anyone_waiting() {
    let mut note: String = (0..200_000).map(|i| format!("Line {i} is teh one.\n")).collect();
    note.push_str("teh end");
    let since = std::time::Instant::now();
    assert!(over_source(&note, "Line 150000 is teh one.\nLine 150001 is teh one.", "Line 150000 is the one.\nLine 150001 is the one.").is_none(), "over 4 MB");
    note.truncate(note.char_indices().filter(|(i, c)| *i < 4_000_000 && *c == '\n').last().unwrap().0);
    let was: String = (100_000..100_050).map(|i| format!("Line {i} is teh one.\n")).collect();
    let out = over_source(&note, &was, &was.replace("teh", "the")).unwrap();
    assert_eq!(out.matches("the one").count(), 50);
    assert!(since.elapsed().as_secs() < 20, "{:?}", since.elapsed());
}

/// Of the source's own search, a line as long as a drawing's or a saved page's.
#[test]
fn a_very_long_line_doesnt_keep_anyone_waiting() {
    let note = "x".repeat(2_000_000) + "\nSee [[Plan]] teh end";
    let since = std::time::Instant::now();
    assert!(over_source(&note, "See Plan teh end", "See Plan the end").unwrap().ends_with("x\nSee [[Plan]] the end"));
    assert!(since.elapsed().as_secs() < 10, "{:?}", since.elapsed());
}

/// All a link says taken out would leave "a[[Project|]] big cat", which draws the page's name.
#[test]
fn a_link_is_never_left_without_words() {
    for (copy, was, now) in [
        ("a [[Project|very]] big cat", "a very big cat", "a big cat"),
        ("a [very](https://x.co) big cat", "a very big cat", "a big cat"),
        ("a [very very](https://x.co) big cat", "a very very big cat", "a big cat"),
        ("[Well](https://x.co) a cat", "Well a cat", "a cat"),
    ] {
        assert_eq!(over_source(copy, was, now), None, "{copy:?}");
    }
    assert_eq!(into("a [very big](https://x.co) cat", "a very big cat", "a big cat"), "a [big](https://x.co) cat");
    // Empty before, and nothing to do with the fix.
    assert_eq!(into("teh [](https://x.co) cat", "teh cat", "the cat"), "the [](https://x.co) cat");
}

/// With a drawn name first, the second of two alike passed for the first.
#[test]
fn two_pieces_alike_are_two_places() {
    let note = "> [!note]\n> teh words";
    assert_eq!(into(note, "Note\nteh words", "Note\nthe words"), "> [!note]\n> the words");
    assert_eq!(over_source(&format!("{note}\n\n{note}"), "Note\nteh words", "Note\nthe words"), None);
    let code = "```rust\nlet x = 1;\n```";
    assert_eq!(over_source(&format!("{code}\n\n{code}"), "Rust\nlet x = 1;", "Rust\nlet x = 2;"), None);
}

/// The words were put together after Iris read them: the answer was never about "cannot".
#[test]
fn words_joined_since_are_another_text() {
    for (copy, was, now) in [
        ("We cannot attend", "We can not attend", "We will not attend"),
        ("Buy a notebook", "Buy a note book", "Buy a good book"),
        ("We **can**not attend", "We can not attend", "We will not attend"),
        ("We can\u{200B}not attend", "We can not attend", "We will not attend"),
        ("We cannot attend teh", "We can not attend teh", "We can not attend the"),
    ] {
        assert_eq!(over_source(copy, was, now), None, "{copy:?}");
        assert!(!super::finds(copy, was), "{copy:?}");
    }
    // The edge of a cell stands for a space.
    assert_eq!(into("|teh|cat|\n|---|---|\n|a|b|", "teh cat\na b", "the cat\na b"), "|the|cat|\n|---|---|\n|a|b|");
}

/// Each pasted over itself by hand in the real Obsidian (Windows, 2026-12-29).
#[test]
fn a_list_obsidian_would_number_anew_is_known() {
    for t in ["1. a\n1. b\n1. c", "1. a\n2. b\n\n1) c\n2) d", "1. a\n3. b\n4. c", "1. a\n\n1. b\n\n2. c", "1. a\n    - x\n1. b", "1. a\n2. b\n\n7. c",
        "> 1. a\n> 1. b", "1. a\ntext\n1. b", "1. a\n\n   text\n\n1. b", "1. a\n    1. x\n    1. y\n2. b", "1. a\n\n\n1. b", "1. a\n\n> q\n\n1. b", "%%\n1. a\n1. b\n%%",
        "3. one\n4. two\n\n2024) no"] {
        assert!(renumbered(t), "{t:?}");
    }
    for t in ["5. a\n6. b\n7. c", "1. a\n2. b\n\ntext\n\n1. c\n2. d", "1. a\n    1. x\n    2. y\n2. b", "2024) no\n\nend", "1. a\n- x\n1. b", "```\n1. a\n1. b\n```",
        "1. a\n# H\n1. b", "1. a\n\n# H\n\n1. b", "1. a\n\n---\n\n1. b", "1. a\n\n```\nx\n```\n\n1. b"] {
        assert!(!renumbered(t), "{t:?}");
    }
    // Lists as people have them.
    for t in ["1. Budget\n2. Dates\n    - spring\n    - autumn\n3. End\n\n## Then\n\n1. One\n\t1. deep\n\t2. deeper\n2. Two", "9. a\n10. b\n\n    more\n\n11. c", "> 1. a\n> 2. b\n\nIt was 5. May\n\n1. c", "10.5 is a number\n1.2 too", "**1.** a\n**1.** b", ""] {
        assert!(!renumbered(t), "{t:?}");
    }
}
