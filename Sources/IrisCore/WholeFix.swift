import Foundation

/// A Fix corrects what's there: everything the writer wrote is still in it. Asked without part
/// numbers, the model sometimes answers with only the lines it corrected, so a list of nine came
/// back as three. Nothing else would notice: an answer that's too short looks like any other.
enum WholeFix {
    /// Half of a line's letters say it's the same line, corrected ("wen r u cming").
    static let sameLine = 0.5
    /// How much better than any other line it has to fit, when no number says which one it is.
    static let clearlyBetter = 0.15
    /// A proofread takes out a word or two, never a run this long with nothing in its place.
    static let longRun = 8

    /// `answer` with all of `draft` in it: as it came when nothing is missing, and otherwise with the
    /// parts it left out back in their places, as the writer typed them. Nil when text is missing and
    /// it isn't plain which parts the answer holds.
    static func keeping(_ draft: String, in answer: String) -> String? {
        guard answer != draft else { return answer }
        let parts = FixChunker.splitRaw(draft)
        guard loses(draft, parts: parts, in: answer) else { return answer }
        return puttingBack(parts, around: answer)
    }

    /// Whether something the writer wrote is gone from `answer` with nothing in its place: a whole
    /// line or sentence, or a long run of words inside one.
    static func loses(_ draft: String, parts: [FixChunk], in answer: String) -> Bool {
        var runs: [(removed: Int, added: Int)] = [], inRun = false
        // For each part, the words of it that are gone and the runs of changes they went in.
        var gone = [Int](repeating: 0, count: parts.count), wentIn = [[Int]](repeating: [], count: parts.count)
        let ends = parts.reduce(into: [Int]()) { ends, part in
            ends.append((ends.last ?? 0) + part.lead.utf8.count + part.core.utf8.count + part.trail.utf8.count)
        }
        let bytes = draft.utf8
        var at = bytes.startIndex, offset = 0, part = 0
        for segment in WordDiff.diff(draft, answer) {
            switch segment {
            case .same(let s):
                // A space between two changes doesn't end the run.
                if words(s) > 0 { inRun = false }
                offset += s.utf8.count
                at = bytes.index(at, offsetBy: s.utf8.count)
            case .added(let s):
                if !inRun { runs.append((0, 0)); inRun = true }
                runs[runs.count - 1].added += words(s)
            case .removed(let s):
                if !inRun { runs.append((0, 0)); inRun = true }
                let end = offset + s.utf8.count
                while offset < end {
                    while part < ends.count - 1, ends[part] <= offset { part += 1 }
                    let stop = part == ends.count - 1 ? end : min(end, ends[part])
                    let next = bytes.index(at, offsetBy: stop - offset)
                    let count = words(String(draft[at..<next]))
                    if count > 0 {
                        gone[part] += count
                        runs[runs.count - 1].removed += count
                        if wentIn[part].last != runs.count - 1 { wentIn[part].append(runs.count - 1) }
                    }
                    (at, offset) = (next, stop)
                }
            }
        }
        if runs.contains(where: { $0.removed >= longRun && $0.added * 2 < $0.removed }) { return true }
        return parts.indices.contains { k in
            // Most of it: a word like "the" can seem to be there still because another line has one.
            guard gone[k] > 0, gone[k] * 5 >= words(parts[k].core) * 3 else { return false }
            let removed = wentIn[k].reduce(0) { $0 + runs[$1].removed }
            let added = wentIn[k].reduce(0) { $0 + runs[$1].added }
            return added == 0 || (removed - added >= gone[k] && added * 2 < removed)
        }
    }

    /// The draft with each of the answer's lines in the place of the line it corrects. Nil unless every
    /// one of them is plainly one of the draft's, in the draft's order, and whole.
    private static func puttingBack(_ parts: [FixChunk], around answer: String) -> String? {
        let answered = FixChunker.splitRaw(answer).filter { words($0.core) > 0 }
        guard !answered.isEmpty, answered.count <= parts.count, answered.count * parts.count <= 2500 else { return nil }
        let old = parts.map { FixPartMatch.Line($0.core) }, new = answered.map { FixPartMatch.Line($0.core) }
        // How well answered line i fits part j, a little better when both carry the same number.
        let fits = new.map { n in
            old.map { o -> Double in
                let like = FixPartMatch.likeness(n.letters, o.letters, atLeast: sameLine)
                guard like >= sameLine else { return 0 }
                return like + (n.number != nil && n.number == o.number ? 2 * clearlyBetter : 0)
            }
        }
        // The best way to give every answered line a part of its own, in order.
        var best = [[Double]](repeating: [Double](repeating: 0, count: parts.count + 1), count: new.count + 1)
        for i in stride(from: new.count - 1, through: 0, by: -1) {
            for j in stride(from: parts.count - 1, through: 0, by: -1) {
                best[i][j] = max(best[i][j + 1], best[i + 1][j], fits[i][j] > 0 ? fits[i][j] + best[i + 1][j + 1] : 0)
            }
        }
        var whole = parts, i = 0, j = 0
        while i < new.count {
            guard j < parts.count else { return nil }
            guard fits[i][j] > 0, best[i][j] == fits[i][j] + best[i + 1][j + 1], best[i][j] > best[i][j + 1] else {
                j += 1
                continue
            }
            let was = parts[j], now = answered[i].core
            // "Call Tom" and "Cal Tim" are both close to "Call Tim": the wrong one would be written over.
            if now != was.core {
                let next = parts.indices.filter { $0 != j }.map { fits[i][$0] }.max() ?? 0
                guard fits[i][j] - next >= clearlyBetter else { return nil }
            }
            let text = old[j].number == nil ? now : new[i].under(old[j].mark)
            // Two lines run together, or half of one.
            let had = words(was.core)
            guard abs(words(text) - had) <= 1 + had / 4 else { return nil }
            whole[j] = FixChunk(lead: was.lead, core: text, trail: was.trail)
            i += 1
            j += 1
        }
        return FixChunker.reconstruct(whole)
    }

    /// Words, and emoji, which are something the writer wrote too.
    private static func words(_ text: String) -> Int {
        let words = FixGuard.wordCount(text)
        guard text.utf8.contains(where: { $0 >= 0xE2 }) else { return words }
        return words + text.reduce(0) { count, c in
            guard let first = c.unicodeScalars.first else { return count }
            let emoji = first.properties.isEmojiPresentation || (first.properties.isEmoji && c.unicodeScalars.contains("\u{FE0F}"))
            return count + (emoji ? 1 : 0)
        }
    }
}
