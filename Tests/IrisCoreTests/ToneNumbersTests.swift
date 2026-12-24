import Testing
@testable import IrisCore

@Suite struct ToneNumbersTests {
    @Test(arguments: [
        // A zero too many, or one too few, wherever the sentence put the amount.
        ("$1000000 , pls pay it by Friday at 10:30 am.", "Please pay $10,000,000 by Friday at 10:30 am.",
         "Please pay $1000000 by Friday at 10:30 am."),
        ("we need 1.5 million by march", "We require 1.5 billion by March.", "We require 1.5 million by March."),
        ("he owes me $500k", "He owes me $5 million.", "He owes me $500k."),
        ("have you got change for 3000?", "Do you have change for ₹300?", "Do you have change for ₹3000?"),
        // Said twice, put right twice.
        ("the rent is 12000, send it today", "The rent is 1,200. Please send the 1,200 today.",
         "The rent is 12000. Please send the 12000 today."),
        // Minutes nobody gave, and a time that became another.
        ("i'll be at the shop by 6 pm", "I will be at the shop by 6:30 PM.", "I will be at the shop by 6 PM."),
        ("lunch is 1-3 today", "Lunch is from 1:30 p.m. to 3:00 p.m. today.", "Lunch is from 1 p.m. to 3:00 p.m. today."),
        ("the train leaves at 5:45", "The train departs at 5:15.", "The train departs at 5:45."),
        ("come at 5pm", "Please come at 6.", "Please come at 5pm."),
        // The same thing counted, a percentage, a slip in a long number.
        ("been waiting 2 weeks for this", "I have been waiting for this for 3 weeks.", "I have been waiting for this for 2 weeks."),
        ("2 din se wait kar raha hu", "I have been waiting for 10 days.", "I have been waiting for 2 days."),
        ("sales are up 14% again", "Sales have risen by 41% again.", "Sales have risen by 14% again."),
        ("ticket 4471 is still open", "Ticket 4417 remains open.", "Ticket 4471 remains open."),
        ("bus from bay 4 pls", "Please take the bus from bay 40.", "Please take the bus from bay 4."),
        ("version 2.1.4 crashes", "Version 2.1.5 crashes.", "Version 2.1.4 crashes."),
        ("come on the 21st", "Please come on the 22nd.", "Please come on the 21st."),
        // A Hindi multiplier isn't put into an English answer.
        ("20 hazaar rupaye bhej do", "Please send 2,000 rupees.", "Please send 20000 rupees."),
    ])
    func aNumberTheModelChangedIsPutBack(_ draft: String, _ model: String, _ kept: String) {
        #expect(ToneNumbers.keepingNumbers(of: draft, in: model) == kept)
    }

    @Test(arguments: [
        ("can we meet at 3pm", "Could we meet at 3:00 PM?"),
        ("free at 4?", "Are you free at 4:00?"),
        ("the train is at 17:00", "The train leaves at 5 PM."),
        ("meet at 5.30", "Let's meet at 5:30."),
        ("see you at half 6", "See you at 6:30."),
        ("subah 7 bajkar 10 minute pe aana", "Please come at 7:10 AM."),
        ("we raised 1.5k", "We raised 1,500."),
        ("budget is 1000000", "The budget is 1 million."),
        ("budget is $2.5m", "The budget is $2.5 million."),
        ("1 lakh 20 hazaar lagega", "It will cost 1,20,000."),
        ("it was 2 lakh", "It was 200,000."),
        ("६५० रुपये दे दो", "Please pay ₹650."),
        ("send 12 of them", "Please send a dozen of them."),
        ("send twenty five chairs and 2 tables", "Please send 25 chairs and two tables."),
        ("call me on 98765 43210", "Please call me on 9876543210."),
        ("call me on 9876543210", "Please call me on 98765 43210."),
        ("das baje aana, 2 log honge", "Please come at 10. There will be a couple of people."),
        // What the writer left out, said: not a wrong number.
        ("they quoted 6.5 lakhs, last year it was 4", "They quoted 6.5 lakhs. Last year it was 4 lakhs."),
        ("we need 2 mil", "We need 2,000,000."),
        ("i paid 10 grand for it", "I paid 10000 for it."),
        ("budget is 5 K", "The budget is 5000."),
        ("the flat is 12 L", "The flat is 1,200,000."),
        ("it cost 2 stacks", "It cost 2000."),
        ("get 2 doz eggs", "Please get 24 eggs."),
        ("15 tys zł", "15 000 zł."),
        ("between 2 and 3 lakh", "Between 200,000 and 300,000."),
        ("meet at 5 thirty", "Meet at 5:30."),
        ("class of 98", "The class of 1998."),
        ("size 9.5", "Size 9½."),
        // Worked out from what the writer gave.
        ("3 nights @ 2000", "₹6,000 for three nights."),
        ("save 50 a day", "Save 350 a week."),
        ("an hour after 3pm", "At 4 PM."),
        ("paid 300 of 1000", "I still owe 700."),
        // Another measure of the same thing.
        ("get 1000 g of flour", "Please get 1 kg of flour."),
        ("it takes 90 minutes", "It takes 1.5 hours."),
        ("need it in 48 hours", "I need it within 2 days."),
        ("half of the 80 people left", "40 people left."),
        ("the 90s were great", "The 1990s were great."),
        ("covers cost 200 each, we need 5", "We need 5 covers, 1,000 in total."),
        // A number left out, one made up, and a list's own.
        ("we need 40 chairs by 5", "We need chairs by 5."),
        ("send the file, the cover and the notes to 4 people", "Please send 4 people:\n1. The file\n2. The cover\n3. The notes"),
        // Nothing ties the two together, or there's more than one it could be.
        ("30 of the cups were broken", "There were 170 good cups."),
        ("throw out the 30 broken cups", "Please keep the 170 good cups."),
        ("pay 300 to asha and 500 to ravi", "Pay Asha 3,000 and Ravi 5,000."),
        // Swapped places: which is right can't be told from the numbers.
        ("pay 300 to asha and 500 to ravi", "Pay Ravi 300 and Asha 500."),
        ("20 plants are left, do sau rupaye do", "Give me 200 rupees for the rest of the plants."),
    ])
    func anythingElseIsLeftAsTheModelWroteIt(_ draft: String, _ model: String) {
        #expect(ToneNumbers.keepingNumbers(of: draft, in: model) == model)
    }

    /// The whole way through, as the app asks for it: a tone gets the check, and says so in its diff.
    @Test func aToneGoesThroughTheCheck() async throws {
        let rewriter = Rewriter(generator: FakeGenerator(outputs: ["Please pay $10,000,000 by Friday at 10:30 am."]))
        var result: RewriteResult?
        for try await event in rewriter.run("$1000000 , pls pay it by Friday at 10:30 am.", mode: .professional) {
            if case .finished(let r) = event { result = r }
        }
        #expect(result?.text == "Please pay $1000000 by Friday at 10:30 am.")
    }

    @Test func aLongAnswerIsReadQuickly() {
        let draft = String(repeating: "pay 120 to bay 7 at 5:30 pm, ref 99812 ", count: 200) + "and 3000"
        let model = String(repeating: "Please pay 120 to bay 7 at 5:30 PM, reference 99812. ", count: 200) + "and 300"
        let clock = ContinuousClock()
        let took = clock.measure { _ = ToneNumbers.keepingNumbers(of: draft, in: model) }
        #expect(took < .seconds(2))
    }
}
