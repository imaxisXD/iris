import Foundation
import Testing
@testable import IrisCore

/// A corrected line has to land on the line it corrects. In a list under a heading the model can
/// write the text of one line under the number of another ("§7 8. …"), which used to put that
/// line where its neighbour stood: one line gone, the other there twice.
@Suite struct FixPartMatchTests {
    private static func answer(_ raw: String, to draft: String, piece: Int = 5) -> (FixEditStreamParser.Outcome, [String]) {
        var parser = FixEditStreamParser(original: draft, chunks: FixChunker.split(draft), marked: true)
        var shown: [String] = [], rest = Substring(raw)
        while !rest.isEmpty {
            if let partial = parser.append(String(rest.prefix(piece))) { shown.append(partial) }
            rest = rest.dropFirst(piece)
        }
        return (parser.finish(), shown)
    }

    private static func list(_ lines: [String], heading: String = "Notes from the call") -> String {
        ([heading] + lines).joined(separator: "\n")
    }

    @Test(arguments: [
        // The number of its own line, the text of the next.
        (["1) Meeting room is booked", "2) Charge the camera", "3) Review last weeks numbers"],
         "§3 2) Review last week's numbers", 3, "3) Review last week's numbers"),
        // The number and the text of the next.
        (["1. Budget for Q3", "2. New hires start date", "3. Any other bussiness"], "§3 3. Any other business", 3, "3. Any other business"),
        // The text of the next, and no number.
        (["1.  Who is presenting", "2.  Definately bring a jacket"], "§2 Definitely bring a jacket", 2, "2.  Definitely bring a jacket"),
        // Its own text, the number of the next.
        (["1. Buy stamps", "2. Print the form", "3. Call Sam"], "§3 3. Print the forms", 2, "2. Print the forms"),
        // The text of a line further up, or further down.
        (["1. Definately bring a jacket", "2. Buy stamps", "3. Print the forms"], "§4 3. Definitely bring a jacket", 1, "1. Definitely bring a jacket"),
        (["1. Who is presenting", "2. Buy stamps", "3. Definately bring a jacket"], "§2 1. Definitely bring a jacket", 3, "3. Definitely bring a jacket"),
        // The line after the list has no number, and doesn't get one.
        (["1. Buy stamps for the letters", "Can everyone confirm by tomorow?"], "§2 1. Can everyone confirm by tomorrow?", 2, "Can everyone confirm by tomorrow?"),
        // No numbers, one word, and scripts without cases or spaces.
        (["- Water the plants", "- Recieve the parcel before six"], "§2 - Receive the parcel before six", 2, "- Receive the parcel before six"),
        (["1. Milk", "2. Appels"], "§2 1. Apples", 2, "2. Apples"),
        (["1. दूध और ब्रेड लाना है", "2. कल मीटिग पाँच बजे है"], "§2 1. कल मीटिंग पाँच बजे है", 2, "2. कल मीटिंग पाँच बजे है"),
        (["1. laptop ka charger lana", "2. report submit krni hai aaj"], "§2 1. report submit karni hai aaj", 2, "2. report submit karni hai aaj"),
        (["・牛乳を買う", "・会議わ五時から"], "§2 ・会議は五時から", 2, "・会議は五時から"),
        // A line as it stands, copied over another one, and the next one's number on words that are
        // nobody's: what the writer typed stays.
        (["- New hires start date", "- Buy stamps for the letters"], "§2 - Buy stamps for the letters", 0, ""),
        (["1) Buy stamps", "2) Milch kaufen"], "§2 2) Fetch some milk", 0, ""),
    ])
    func putsAnotherLinesTextWhereItBelongs(lines: [String], raw: String, line: Int, fixed: String) {
        var right = lines
        if line > 0 { right[line - 1] = fixed }
        for piece in [1, 5, 400] {
            for end in ["", "\n"] {
                let (outcome, shown) = Self.answer(raw + end, to: Self.list(lines), piece: piece)
                #expect(outcome == .edited(Self.list(right), changedChunks: line > 0 ? 1 : 0))
                #expect(shown.allSatisfy { $0 == Self.list(right) }, "a line was on screen in another's place: \(shown)")
            }
        }
    }

    /// Once the model is a line off it often stays so to the end of the list.
    @Test func putsBackEveryLineAfterASlip() {
        let lines = ["1) Pay the electricity bill", "2) Its too far from the office", "3) Move the standup to ten",
                     "4) The report need a summary", "Reply here if something dont work."]
        let raw = """
            §2 2) It's too far from the office
            §3 3) Move the standup to ten
            §4 4) The report needs a summary
            §5 5) Reply here if something doesn't work.
            """
        let right = [lines[0], "2) It's too far from the office", lines[2], "4) The report needs a summary",
                     "Reply here if something doesn't work."]
        #expect(Self.answer(raw, to: Self.list(lines)).0 == .edited(Self.list(right), changedChunks: 3))
    }

    /// The line that has its own fix keeps it, whichever of the two comes first.
    @Test func leavesALineThatHasItsFix() {
        let lines = ["1. Recieve the parcel before six", "2. Buy stamps", "3. Definately bring a jacket"]
        let right = Self.list(["1. Receive the parcel before six", lines[1], "3. Definitely bring a jacket"])
        #expect(Self.answer("§2 1. Receive the parcel before six\n§3 2. Receive a parcel before six\n§4 3. Definitely bring a jacket",
                            to: Self.list(lines)).0 == .edited(right, changedChunks: 2))
        #expect(Self.answer("§2 1. Receive the parcel before six\n§3 2. Definitely bring the jacket\n§4 3. Definitely bring a jacket",
                            to: Self.list(lines)).0 == .edited(right, changedChunks: 2))
    }

    @Test(arguments: [
        ("1. Recieve the parcel", "1. Receive the parcel", ["2. Buy stamps"]),
        // One word, and the right word further down.
        ("- Bred", "- Bread", ["- Bread", "- Butter"]),
        ("- Sope", "- Soap", ["- Soap", "- Soup"]),
        ("- thx", "- Thanks", ["- Thanks"]),
        // Items that look alike, and the same item twice.
        ("1. Call Ana", "1. Call Anna", ["2. Call Anne", "3. Call Hannah"]),
        ("1. Call Anne tomorow", "1. Call Anne tomorrow", ["2. Call Anna tomorrow", "3. Call Anne"]),
        ("- Recieve the parcel", "- Receive the parcel", ["- Recieve the parcel", "- Receive the parcel"]),
        // Numbers, and an item that starts with one of its own.
        ("- 19 euro", "- 19 euros", ["- 19 euros", "- 9 euros"]),
        ("- 9 bottel", "- 9 bottles", ["- 6 bottles", "- 12 eggs"]),
        ("- 5 30 with Sam", "- 5:30 with Sam", ["- 5:30 with Tom"]),
        // A heavy rewrite, a translated line, and a typing slip.
        ("- me go shop yesterday buy food", "- I went to the shop yesterday to buy food", ["- Go to the shop tomorrow"]),
        ("- u r gr8", "- You are great", ["- You are late again"]),
        ("- kal subah report bhejna hai", "- We need to send the report tomorrow morning", ["- Send the invoice tomorrow"]),
        ("- Den Zahnarzt anrufen", "- Call the dentist", ["- Call the florist"]),
        ("- कल मीटिग पाँच बजे है", "- कल मीटिंग पाँच बजे है", ["- कल मीटिंग छह बजे है"]),
        ("- teh", "- The", ["- The", "- Then"]),
        // No letters at all, like the line below it.
        ("- thank you so much", "- 🙏", ["- 👍"]),
        // A list the writer misnumbered: two lines are "2.", so one of them may become the "3.".
        ("2. Print the form", "3. Print the forms", ["2. Buy stamps", "3. Call Sam"]),
    ])
    func keepsALinesOwnFix(was: String, fixed: String, others: [String]) {
        for lines in [[was] + others, others + [was]] {
            let draft = Self.list(lines), k = lines.firstIndex(of: was)! + 2
            let (outcome, _) = Self.answer("§\(k) \(fixed)", to: draft)
            var right = lines
            right[k - 2] = fixed
            #expect(outcome == .edited(Self.list(right), changedChunks: 1))
        }
    }

    private typealias Case = (lines: [String], raw: String, line: Int, fixed: String)

    /// The lines as typed, the model's answer, and the line it fixes (from 1; 0: none) as it should read.
    /// Whatever the model mixed up, no line's text ends up standing for another's.
    private static func check(_ lines: [String], _ raw: String, _ line: Int, _ fixed: String) {
        var right = lines
        if line > 0 { right[line - 1] = fixed }
        let (outcome, shown) = answer(raw, to: list(lines))
        #expect(outcome == .edited(list(right), changedChunks: line > 0 ? 1 : 0))
        #expect(shown.allSatisfy { $0 == list(right) || $0 == list(lines) }, "\(shown)")
    }

    private static let alike: [Case] = [
        // The number and the short forms are its own; the line it's closer to would lose "today".
        (["1) pls call asap", "2) please call as soon as possible today"], "§2 1) please call as soon as possible", 1, "1) please call as soon as possible"),
        (["2) please call as soon as possible today", "1) pls call asap"], "§3 1) please call as soon as possible", 2, "1) please call as soon as possible"),
        (["- pls call asap", "- please call as soon as possible today"], "§2 - please call as soon as possible", 1, "- please call as soon as possible"),
        (["1. thx", "2. Thanks"], "§2 1. Thanks", 1, "1. Thanks"),
        // Nobody's line in full, and not this one's either.
        (["1) Buy stamps", "2) please call as soon as possible today"], "§2 2) please call as soon as possible", 0, ""),
        // One word apart, copied over the other one: with the other's number, its own, and none.
        (["1) deliver the red package", "2) deliver the blue package"], "§2 2) deliver the blue package", 0, ""),
        (["1) deliver the red package", "2) deliver the blue package"], "§2 1) deliver the blue package", 0, ""),
        (["- deliver the red package", "- deliver the blue package"], "§2 - deliver the blue package", 0, ""),
        (["- deliver the blue package", "- deliver the red package"], "§3 - deliver the blue package", 0, ""),
        (["1) deliver the red package", "2) deliver the blue package"], "§2 2) deliver the blue parcel", 0, ""),
        // Fixed and misplaced.
        (["1) deliver the red package", "2) deliver the blu package"], "§2 2) deliver the blue package", 2, "2) deliver the blue package"),
        (["1) deliver the red package", "2) deliver the blu package"], "§2 1) deliver the blue package", 2, "2) deliver the blue package"),
        (["- deliver the red package", "- deliver the blu package"], "§2 - deliver the blue package", 2, "- deliver the blue package"),
        // Its own text with the other's number.
        (["1) deliver the blu package", "2) deliver the red package"], "§2 2) deliver the blue package", 1, "1) deliver the blue package"),
        // Its own fix, when the other line has a word it hadn't.
        (["- He go to school", "- He went to school late"], "§2 - He went to school", 1, "- He went to school"),
        (["- He send the report to Anna", "- He send the report to Anne"], "§2 - He sent the report to Anna", 1, "- He sent the report to Anna"),
        // The same item twice.
        (["1) Call Sam", "2) Call Sam"], "§2 2) Call Sam", 0, ""),
        (["1) Call sam", "2) Call Sam"], "§2 1) Call Sam", 1, "1) Call Sam"),
        // Told apart by a figure, a sign or a picture alone.
        (["- Book room 12 for Monday", "- Book room 13 for Monday"], "§2 - Book room 13 for Monday", 0, ""),
        (["- Pay inv1 today", "- Pay inv today"], "§2 - Pay inv today", 0, ""),
        (["- 1.5 kg rice", "- 15 kg rice"], "§2 - 15 kg rice", 0, ""),
        (["- 5 degrees", "- -5 degrees"], "§2 - -5 degrees", 0, ""),
        (["- C", "- C++"], "§2 - C++", 0, ""),
        (["- 👍", "- 🙏"], "§2 - 🙏", 0, ""),
        // Hindi, Hinglish and Japanese, where a line has no spaces.
        (["1) लाल डिब्बा भेजना है", "2) नीला डिब्बा भेजना है"], "§2 2) नीला डिब्बा भेजना है", 0, ""),
        (["1) लाल डिब्बा भेजना है", "2) नीला डिबबा भेजना है"], "§2 1) नीला डिब्बा भेजना है", 2, "2) नीला डिब्बा भेजना है"),
        (["- lal dabba bhejna hai", "- neela dabba bhejna hai"], "§2 - neela dabba bhejna hai", 0, ""),
        (["・赤い荷物を田中さんに届ける", "・青い荷物を田中さんに届ける"], "§2 ・青い荷物を田中さんに届ける", 0, ""),
        (["・赤い荷物を田中さんに届ける", "・青い荷物お田中さんに届ける"], "§2 ・青い荷物を田中さんに届ける", 2, "・青い荷物を田中さんに届ける"),
    ]

    /// Two lines that say nearly the same thing.
    @Test(arguments: alike)
    func tellsLinesThatAreAlikeApart(lines: [String], raw: String, line: Int, fixed: String) {
        Self.check(lines, raw, line, fixed)
    }

    private static let near: [Case] = [
        // Another form of its own word, beside a line that is right and only looks like it.
        (["- I run the shop yesterday", "- I rang the shop yesterday"], "§2 - I ran the shop yesterday", 1, "- I ran the shop yesterday"),
        (["- I rang the shop yesterday", "- I run the shop yesterday"], "§3 - I ran the shop yesterday", 2, "- I ran the shop yesterday"),
        (["1. I run the shop", "2. I rang the shop"], "§2 1. I ran the shop", 1, "1. I ran the shop"),
        (["- We sit at the back", "- We seat at the back"], "§2 - We sat at the back", 1, "- We sat at the back"),
        (["- He get the keys", "- He goat the keys"], "§2 - He got the keys", 1, "- He got the keys"),
        (["- take", "- tool"], "§2 - took", 1, "- took"),
        // The other one has a plural, or the same small words.
        (["- I go shop", "- I go to shops"], "§2 - I go to shop", 1, "- I go to shop"),
        (["- The key was there", "- The keys were there"], "§2 - The key is there", 1, "- The key is there"),
        (["- I run the shop", "- I ran the shops"], "§2 - I ran the shop", 1, "- I ran the shop"),
        (["- We went to there house", "- We went to three houses"], "§2 - We went to their house", 1, "- We went to their house"),
        (["- Its a apple", "- Its an apples"], "§2 - It's an apple", 1, "- It's an apple"),
        // Its own words with the other's number, and words that can be either's: as typed.
        (["1) I run the shop", "2) I rang the shop"], "§2 2) I ran the shop", 0, ""),
        (["- I run the shop", "- I ran teh shop"], "§2 - I ran the shop", 0, ""),
        (["- wash the car", "- wsh the cat"], "§2 - wash the cat", 0, ""),
        // Never a letter or an ending from a line that may be right.
        (["- I go to the shop", "- I went to the shops"], "§2 - I went to the shop", 0, ""),
        // Copied over the other one, a letter apart.
        (["- deliver the bed package", "- deliver the red package"], "§2 - deliver the red package", 0, ""),
        (["- I run the shop", "- I ran the shop"], "§2 - I ran the shop", 0, ""),
        // A name is no other form of a name.
        (["- Call Anna today", "- Call Ane today"], "§2 - Call Anne today", 2, "- Call Anne today"),
        // A word that only starts like the old one may be the other line's, which has it misspelled.
        (["- bananas", "- bred"], "§2 - bread", 0, ""),
        (["- meet at five", "- meet at fuor"], "§2 - meet at four", 0, ""),
        (["- deliver the blue package", "- deliver the blak package"], "§2 - deliver the black package", 0, ""),
        // The other one but for a full stop or an apostrophe, which may be right as it is.
        (["- They was ready.", "- They were ready"], "§2 - They were ready.", 0, ""),
        (["- He come to the shops", "- He came to the shop's"], "§2 - He came to the shops", 0, ""),
        // The other one's number, and a word put right in it.
        (["- 33 92 26 they foot it", "- 33 29 62 they foot it"], "§2 - 33 29 62 they feet it", 0, ""),
        (["- Room 21, I ran there", "- Room 12, I run there"], "§2 - Room 12, I ran there", 0, ""),
        // Another verb for its own, and a longer or shorter word in the other line, which is right as it is.
        (["1. I am at the courthouse yesterday", "2. I was at the court yesterday"], "§2 1. I was at the courthouse yesterday", 1, "1. I was at the courthouse yesterday"),
        (["- I was at the court yesterday", "- I am at the courthouse yesterday"], "§3 - I was at the courthouse yesterday", 2, "- I was at the courthouse yesterday"),
        (["- I am at the court yesterday", "- I was at the courthouse yesterday"], "§2 - I was at the court yesterday", 1, "- I was at the court yesterday"),
        (["- He buy a book for Robert", "- He bought a book for Rob"], "§2 - He bought a book for Robert", 1, "- He bought a book for Robert"),
        (["1. I am meeting Robert yesterday", "2. I was meeting Rob yesterday"], "§2 1. I was meeting Robert yesterday", 0, ""),
        (["- I am meeting Rob yesterday", "- I was meeting Robert yesterday"], "§2 - I was meeting Rob yesterday", 1, "- I was meeting Rob yesterday"),
        (["- I is happy with the price", "- I am happy with the prices"], "§2 - I am happy with the price", 0, ""),
        (["- I go to the cart", "- I went to the car"], "§2 - I went to the cart", 0, ""),
        (["- I went to the car", "- I go to the cart"], "§3 - I went to the cart", 0, ""),
        (["- They is at the coast", "- They are at the cost"], "§2 - They are at the coast", 0, ""),
        // One word apart, and one of theirs misspelled that this line has right: it can be either's.
        (["- paint the bed", "- pant te red"], "§2 - paint the red", 0, ""),
        // The other one but for its question mark, its apostrophe.
        (["- They are ready.", "- They were ready?"], "§2 - They were ready.", 0, ""),
        (["1. They are ready.", "2. They were ready?"], "§2 2. They were ready.", 0, ""),
        (["- I go to the shops", "- I went to the shop's"], "§2 - I went to the shops", 0, ""),
        (["- We go.", "- We went?"], "§2 - We went.", 0, ""),
        (["- I go to the Park", "- I went to the park"], "§2 - I went to the Park", 0, ""),
        // More than a word from its own, and only capitals from the other one: a slip, as a model really made it.
        (["8. Pick up the cake on Sunday", "9. Pick up grandma on sunday"], "§2 10. Pick up Grandma on Sunday", 2, "9. Pick up Grandma on Sunday"),
        // The same digits in another order are another number.
        (["- 12 34 56", "- 21 43 65"], "§2 - 21 43 65", 0, ""),
        (["- 21 43 65", "- 12 34 56"], "§3 - 21 43 65", 0, ""),
        (["- Room 12 at five", "- Room 21 at fiv"], "§2 - Room 21 at five", 2, "- Room 21 at five"),
        (["- Cal 555 0123", "- Call 555 0132"], "§2 - Call 555 0123", 1, "- Call 555 0123"),
        (["- Room 1.2 is fre", "- Room 2.1 is free"], "§2 - Room 1.2 is free", 1, "- Room 1.2 is free"),
        (["- 5$ for lunch", "- 5$ for dinner"], "§2 - $5 for lunch", 1, "- $5 for lunch"),
    ]

    /// A text leaves the line it was written for only when it's clearly another's.
    @Test(arguments: near)
    func keepsWhatIsAsCloseToItsOwn(lines: [String], raw: String, line: Int, fixed: String) {
        Self.check(lines, raw, line, fixed)
    }

    /// The end of a long line counts as much as its start.
    @Test func neverCutsTheEndOffALongLine() {
        let long = "- We met on Monday and talked about the plan for the new office, the move, the desks and who sits where, "
            + "and then about the budget for the spring, the hiring of two people for the front desk, the party for the team "
            + "in June, and the trip to the coast that Anna wants to book before the prices go up again, and Anna will send "
            + "the notes to everybody on Friday, with the list of open points and the names of those who said they would do them"
        #expect(long.count > 400)
        for count in [150, 220, 262, 299, 303, 312, 350, long.count - 30, long.count - 5] {
            Self.check(["- Buy stamps", long], "§2 " + long.prefix(count), 0, "")
        }
        // All of it, put right.
        Self.check(["- Buy stamps", long.replacingOccurrences(of: "would", with: "woud")], "§2 " + long, 2, long)
        Self.check(["- Buy stamps", long.replacingOccurrences(of: "talked", with: "talkd")], "§2 " + long, 2, long)
    }

    private static let short: [Case] = [
        (["- milk", "- bread"], "§2 - bread", 0, ""),
        (["- bread", "- milk"], "§3 - bread", 0, ""),
        (["1. milk", "2. bread"], "§2 1. bread", 0, ""),
        (["1. milk", "2. bread"], "§2 2. bread", 0, ""),
        (["- milk", "- bred"], "§2 - bread", 2, "- bread"),
        (["- Milk", "- Sope"], "§2 - Soap", 2, "- Soap"),
        (["- Tea", "- Ten eggs"], "§2 - Ten eggs", 0, ""),
        (["・牛乳", "・パン"], "§2 ・パン", 0, ""),
        (["・牛乳", "・牛肉"], "§2 ・牛肉", 0, ""),
        (["- दूध", "- चाय"], "§2 - चाय", 0, ""),
    ]

    /// Lines of a word or two. "- Bred" that became "- Bread" stays a fix (`keepsALinesOwnFix`).
    @Test(arguments: short)
    func neverPutsAShortLineThereTwice(lines: [String], raw: String, line: Int, fixed: String) {
        Self.check(lines, raw, line, fixed)
    }

    private static let marks: [Case] = [
        // A minus and a star that belong to the text.
        (["1. Bring water", "-5 degres at night"], "§2 1. -5 degrees at night", 2, "-5 degrees at night"),
        (["1. Bring water", "*importnt* read the rules"], "§2 1. *important* read the rules", 2, "*important* read the rules"),
        (["- Bring water", "**importnt** read the rules"], "§2 - **important** read the rules", 2, "**important** read the rules"),
        (["- Bring water", "- -5 degres at night"], "§2 - -5 degrees at night", 2, "- -5 degrees at night"),
        // Marks with no space after them.
        (["•Buy stamps", "•Recieve the parcel"], "§2 • Receive the parcel", 2, "•Receive the parcel"),
        (["-Buy stamps", "-Recieve the parcel"], "§2 - Receive the parcel", 2, "-Receive the parcel"),
        (["1. Buy stamps", "-Recieve the parcel"], "§2 1. -Receive the parcel", 2, "-Receive the parcel"),
        // Letters and roman numerals.
        (["a) Buy stamps", "b) Recieve the parcel"], "§2 a) Receive the parcel", 2, "b) Receive the parcel"),
        (["a. Buy stamps", "b. Recieve the parcel"], "§2 b. Receive the parcel", 2, "b. Receive the parcel"),
        (["(a) Buy te stamps", "(b) Call Sam"], "§2 (b) Buy the stamps", 1, "(a) Buy the stamps"),
        (["i) Buy stamps", "ii) Recieve the parcel"], "§2 i) Receive the parcel", 2, "ii) Receive the parcel"),
        (["IV. Buy te stamps", "V. Call Sam"], "§2 V. Buy the stamps", 1, "IV. Buy the stamps"),
        (["क) टिकट खरीदो", "ख) कल मीटिग पाँच बजे है"], "§2 क) कल मीटिंग पाँच बजे है", 2, "ख) कल मीटिंग पाँच बजे है"),
        // Japanese ones.
        (["１．牛乳を買う", "２．会議わ五時から"], "§2 １．会議は五時から", 2, "２．会議は五時から"),
        (["1、牛乳を買う", "2、会議わ五時から"], "§2 1、会議は五時から", 2, "2、会議は五時から"),
        (["①牛乳を買う", "②会議わ五時から"], "§2 ①会議は五時から", 2, "②会議は五時から"),
        // A ticked box stays ticked.
        (["- [ ] Buy stamps", "- [x] Recieve the parcel"], "§2 - [ ] Receive the parcel", 2, "- [x] Receive the parcel"),
    ]

    /// The writer's own mark stays in front, whatever kind it is, and nothing that isn't one is taken for it.
    @Test(arguments: marks)
    func keepsTheWritersMark(lines: [String], raw: String, line: Int, fixed: String) {
        Self.check(lines, raw, line, fixed)
    }

    /// The same item twice, each with its own fix.
    @Test func fixesTheSameItemTwice() {
        let lines = ["- Recieve the parcel", "- Buy stamps", "- Recieve the parcel"]
        let right = ["- Receive the parcel", "- Buy stamps", "- Receive the parcel"]
        #expect(Self.answer("§2 - Receive the parcel\n§4 - Receive the parcel", to: Self.list(lines)).0
            == .edited(Self.list(right), changedChunks: 2))
    }

    /// In one go: the plain Fix an answer that can't be read falls back to loses lines of a list itself.
    @Test func fixesTheTextInOneGo() async throws {
        let draft = Self.list(["1. The report need a summary", "2. New hires start date", "3. Any other bussiness"])
        let right = Self.list(["1. The report needs a summary", "2. New hires start date", "3. Any other business"])
        let model = Answers(["§2 1. The report needs a summary\n§3 3. Any other business"])
        let (partials, result) = try await model.check(draft)
        #expect(result == right)
        #expect(model.marked == [true])
        #expect(partials.first == draft.replacingOccurrences(of: "need ", with: "needs "))
        for partial in partials {
            #expect(partial.components(separatedBy: "Any other").count == 2, "the line stood there twice: \(partial)")
        }
    }

    @Test func putsALineBackInOneWindowOfALongText() async throws {
        let blocks = (0..<3).map { b in
            ["Block \(b)"] + (1...9).map { "\($0). Item \("abcdefghj".map(String.init)[$0 - 1]) of block \(b) stays as it is." }
        }
        var typed = blocks
        typed[1][7] = "7. New hires start date."
        typed[1][8] = "8. Any other bussiness."
        var right = typed
        right[1][8] = "8. Any other business."
        let text = { (b: [[String]]) in b.map { $0.joined(separator: "\n") }.joined(separator: "\n\n") }
        #expect(FixChunker.splitWindows(text(typed)).count == 3)
        let model = Answers(["✓", "§8 8. Any other business.", "✓"])
        let (partials, result) = try await model.check(text(typed))
        #expect(result == text(right))
        #expect(model.marked == [true, true, true])
        #expect(partials.allSatisfy { $0.contains("New hires start date") })
    }
}

/// A model that gives these answers, one after the other, a few letters at a time.
private final class Answers: TextGenerator, @unchecked Sendable {
    private let lock = NSLock()
    private var answers: [String]
    private(set) var marked: [Bool] = []

    init(_ answers: [String]) { self.answers = answers }

    func stream(
        _ turns: [PromptTurn], temperature: Float, maxTokens: Int, cacheKey: String?,
        logitBiases: [(Int, Float)], sectionTokenId: Int?
    ) -> AsyncThrowingStream<TextStreamEvent, Error> {
        var rest = Substring(lock.withLock {
            marked.append(sectionTokenId != nil)
            return answers.isEmpty ? "" : answers.removeFirst()
        })
        return AsyncThrowingStream { c in
            while !rest.isEmpty {
                c.yield(.text(String(rest.prefix(4))))
                rest = rest.dropFirst(4)
            }
            c.finish()
        }
    }

    func check(_ draft: String) async throws -> (partials: [String], result: String?) {
        var partials: [String] = [], result: String?
        for try await event in Rewriter(generator: self, fixProtocol: .hybridEdit(.qwen35Fast)).run(draft, mode: .fix) {
            switch event {
            case .partial(let s), .partialPatch(let s): partials.append(s)
            case .finished(let r): result = r.text
            }
        }
        return (partials, result)
    }
}
