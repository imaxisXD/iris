import Foundation
import Testing
@testable import IrisCore

/// Code pasted without backticks is found, and messages that only look a little like code aren't.
@Suite struct CodeSpotterTests {
    private func found(_ text: String) -> [String] { CodeSpotter.ranges(in: text).map { String(text[$0]) } }

    @Test(arguments: [
        "let i = (yi as usize * w + xi as usize) * 4;",
        "for (let i = 0; i < rows.length; i++) {\n  total += rows[i].price;\n}",
        "def load(path):\n    with open(path) as f:\n        return json.load(f)",
        "from pathlib import Path\nimport os",
        "{\n  \"name\": \"iris\",\n  \"version\": \"0.11.0\"\n}",
        "SELECT id, name FROM users WHERE id = 4;",
        ".card { color: red; padding: 4px }",
        "ROOT=\"$(cd ../.. && pwd)\"\nBUILD=\"$ROOT/.build\"",
        "$ npm install --save-dev vite",
        "name: build\non:\n  push:\n    branches: main\njobs:\n  test:\n    steps: all",
        "<div class=\"card\">\n  <Button onClick={save}>Save</Button>\n</div>",
        "fn main() {\n    println!(\"i am here\");\n}",
        "def total\n  @rows.sum\nend",
    ])
    func codeIsFoundWhole(_ code: String) {
        #expect(found(code) == [code])
    }

    @Test(arguments: [
        "i think we should ship it tomorow, what do you think?",
        "Date: Monday\nTime: 5 pm\nPlace: the office",
        "Agenda:\n- budget\n- hiring\n- lunch (if there is time)",
        "Total = 40",
        "Mon -> Tue, and the price is >= 500",
        "can you send me the file(s) by friday; i need them",
        "fix(provider): keep the error type\n\nThe message was lost when it was rethrown",
        "Call get() before you use it, its much faster then the old way",
        "ok ;) see you (maybe)",
        "* milk\n* eggs\n* bread",
        "Hi Sam,\n\n    the meeting have moved to 3.\n\nThanks,\nAnna",
        "let me know if this works for you; if not we can move it",
        "from tomorrow we import the goods our self",
        "class is cancelled today, use the other room",
        "if you want, return it for a refund:",
        "Re: your order #1234 [urgent]",
        "price: 40; size: large; colour: the red one please",
    ])
    func messagesAreLeftToTheModel(_ message: String) {
        #expect(found(message).isEmpty)
    }

    @Test func onlyTheCodeInAMessageIsTaken() {
        let code = "const total = rows.length;\n\nif (total > 0) {\n  // show the count\n  render(total);\n}"
        let message = "hey, this dont work for me:\n\n\(code)\n\nany idea why its happening?"
        #expect(found(message) == [code])
    }

    @Test func aNoteInsideTheCodeIsTheCodes() {
        let code = "def load(path):\n    \"\"\"Read the file\n    and give its rows back.\n    \"\"\"\n    return open(path)"
        #expect(found(code) == [code])
    }

    @Test func rangesSurviveWindowsLineEnds() {
        let text = "this is broke:\r\nlet i = rows[0].id;\r\nplease check"
        #expect(found(text) == ["let i = rows[0].id;"])
    }
}

@Suite struct PastedCodeTests {
    /// A model that would spoil everything it's shown.
    private func fix(_ text: String, answer: String, mode: Mode = .fix) async throws -> RewriteResult {
        try await Rewriter(generator: FakeGenerator(outputs: [answer])).check(text, mode: mode)
    }

    @Test func codeRoundAMessageComesBackByteForByte() async throws {
        let code = "for (let i = 0; i < n; i++) {\n    sum += rows[i];\n}"
        let result = try await fix("this dont work:\n\(code)\nany idea?", answer: "This doesn't work:\n{{1}}\nAny idea?")
        #expect(result.text == "This doesn't work:\n\(code)\nAny idea?")
    }

    @Test func aMessageThatIsAllCodeNeverReachesTheModel() async throws {
        let code = "let i = (yi as usize * w + xi as usize) * 4;"
        for mode in [Mode.fix, .professional] {
            let result = try await fix(code, answer: "SPOILED", mode: mode)
            #expect(result.text == code)
            #expect(result.changedWords == 0)
        }
        #expect(try await fix(code, answer: "SPOILED").verdict == .unchanged)
    }

    @Test func fencesTagsAndPlaceholdersInsideCodeStillComeBack() throws {
        let protector = Protector(glossary: ["rows"])
        for text in [
            "```\nlet a = 1;\n```\nand this:\nlet i = rows[0];\nthx @sam",
            "const t = `{{1}} of {{2}}`;\nconst u = \"https://a.co/x\";\nsee #general",
            "Hello {{1}}\nif (a<b> == c) {\n  go();\n}",
        ] {
            let masked = protector.mask(text)
            #expect(!masked.text.contains("let i"))
            #expect(try protector.restore(masked.text, from: masked) == text)
        }
    }
}

@Suite struct NumberGuardTests {
    @Test(arguments: [
        ("iOS 26 add new things", "iOS 16 adds new things", "iOS 26 adds new things"),
        ("send me 3 file by friday", "send me 5 files by Friday", "send me 3 files by Friday"),
        ("it cost ₹2,499 per month", "it costs ₹2,999 per month", "it costs ₹2,499 per month"),
        ("version 0.9.13 are out", "version 0.9.14 is out", "version 0.9.13 is out"),
        ("we has 25 people here", "we have 25 people and 3 rooms here", "we have 25 people here"),
        ("we sold 40 unit last week", "we sold units last week", "we sold 40 unit last week"),
        ("on 3/4 and 5/6 we was busy", "on 3/4 and 5/7 we were busy", "on 3/4 and 5/6 we were busy"),
    ])
    func aChangedNumberIsPutRight(_ original: String, _ model: String, _ kept: String) {
        #expect(NumberGuard.keepingNumbers(of: original, in: model) == kept)
    }

    @Test(arguments: [
        ("we meet at 5 30 tomorow", "we meet at 5:30 tomorrow"),
        ("its the 21th today", "it's the 21st today"),
        ("pay 1000 now", "pay 1,000 now"),
        ("i need 2 apple", "I need two apples"),
        ("lets do it at five", "let's do it at 5"),
        ("meet at 5 5 pm", "meet at 5 pm"),
        ("that was gr8, see u b4 lunch", "that was great, see you before lunch"),
        ("me 2", "me too"),
        ("its on 12 march", "It's on March 12"),
        ("call 98765 43210", "call 9876543210"),
        // Swapped places in a translation the language check missed: putting them "back" would
        // charge 12 rupees on 2,499 March.
        ("mere khaate se 12 March ko 2,499 rupaye do baar kat gaye", "2,499 rupees were debited twice from my account on 12 March"),
        ("interview ke liye 3 log aaye the, do theek lage", "There were 3 people for the interview, 2 seemed okay."),
    ])
    func theSameNumberWrittenAnotherWayIsLeft(_ original: String, _ model: String) {
        #expect(NumberGuard.keepingNumbers(of: original, in: model) == model)
    }

    @Test func fixPutsTheNumberBackAndKeepsItsOtherFixes() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["iOS 16 adds new features."]))
        #expect(try await rewriter.check("iOS 26 add new features.", mode: .fix).text == "iOS 26 adds new features.")
    }
}
