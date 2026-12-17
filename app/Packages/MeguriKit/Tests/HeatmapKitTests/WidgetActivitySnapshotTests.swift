import Foundation
import Testing
@testable import HeatmapKit

@Suite struct WidgetActivitySnapshotTests {
    #if os(macOS)
    @Test func macAppGroupRequiresTheConfiguredGroupInTheActualEntitlements() {
        let group = "group.test.meguri.dev"
        // Ad hoc app and extension plists name a group without granting access to it.
        #expect(WidgetActivitySnapshot.macAppGroupIdentifier(configured: group, entitledGroups: nil) == nil)
        #expect(WidgetActivitySnapshot.macAppGroupIdentifier(configured: group, entitledGroups: []) == nil)
        #expect(WidgetActivitySnapshot.macAppGroupIdentifier(configured: group, entitledGroups: ["group.test.meguri"]) == nil)
        #expect(WidgetActivitySnapshot.macAppGroupIdentifier(configured: nil, entitledGroups: [group]) == nil)
        #expect(WidgetActivitySnapshot.macAppGroupIdentifier(configured: "", entitledGroups: [""]) == nil)
        #expect(WidgetActivitySnapshot.macAppGroupIdentifier(configured: group, entitledGroups: ["group.test.other", group]) == group)
    }

    @Test func macPlistConfiguredGroupWithoutProcessEntitlementIsUnavailable() throws {
        let identifier = "test.meguri.widget.\(UUID().uuidString)"
        let group = "group.\(identifier)"
        let directory = FileManager.default.temporaryDirectory.appending(path: "\(identifier).bundle")
        defer { try? FileManager.default.removeItem(at: directory) }
        let contents = directory.appending(path: "Contents")
        try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
        let plist = try PropertyListSerialization.data(fromPropertyList: [
            "CFBundleIdentifier": identifier,
            "CFBundlePackageType": "BNDL",
            "MeguriAppGroupIdentifier": group,
        ], format: .xml, options: 0)
        try plist.write(to: contents.appending(path: "Info.plist"))
        let bundle = try #require(Bundle(url: directory))
        try #require(bundle.object(forInfoDictionaryKey: "MeguriAppGroupIdentifier") as? String == group)
        // Reads the package test process's actual SecTask entitlements.
        #expect(WidgetActivitySnapshot.appGroupIdentifier(bundle: bundle) == nil)
    }
    #endif

    /// Saturday 28 November 2026, weeks from Sunday, the next day at 04:00 local (03:00Z).
    static let defaultCounts: [UInt32] = (0..<371).map { (day: Int) -> UInt32 in day % 3 == 0 ? 0 : UInt32(day % 40 + 1) }

    static func sample(counts: [UInt32] = defaultCounts, streak: Int = 2) -> WidgetActivitySnapshot {
        WidgetActivitySnapshot(state: .ready, today: .init(year: 2026, month: 11, day: 28, weekday: 7),
                               firstWeekday: 1, nextDayAt: 1_795_921_200, counts: counts, streak: streak)
    }

    @Test func encodingRoundTripsAndIsByteStable() throws {
        let snapshot = Self.sample()
        let data = snapshot.encoded()
        #expect(data == Self.sample().encoded())
        #expect(WidgetActivitySnapshot.decode(data) == snapshot)
        // Sorted keys, integers only, no wall-clock field.
        let text = try #require(String(data: data, encoding: .utf8))
        #expect(text.hasPrefix(#"{"counts":["#))
        #expect(!text.contains("."))
        #expect(!text.contains("refreshed"))
    }

    @Test func theLongestStreakTravelsWithTheFileAndAnOlderFileStillReads() throws {
        var snapshot = Self.sample(streak: 23)
        snapshot.longestStreak = 61
        #expect(WidgetActivitySnapshot.decode(snapshot.encoded())?.longestStreak == 61)
        #expect(snapshot.shifted(by: 3).longestStreak == 61)
        // A file written before the longest streak was added still decodes, without it.
        let text = String(decoding: Self.sample().encoded(), as: UTF8.self)
        #expect(!text.contains("longestStreak"))
        let older = try #require(WidgetActivitySnapshot.decode(Data(text.utf8)))
        #expect(older.longestStreak == nil)
    }

    @Test func noHistoryIsWrittenAsItsSpecName() throws {
        var snapshot = Self.sample(counts: [UInt32](repeating: 0, count: 371), streak: 0)
        snapshot.state = .noHistory
        let text = try #require(String(data: snapshot.encoded(), encoding: .utf8))
        #expect(text.contains(#""state":"no-history""#))
        #expect(WidgetActivitySnapshot.decode(snapshot.encoded())?.state == .noHistory)
    }

    @Test func anUnknownSchemaOrABrokenFileDecodesToNil() {
        let text = String(decoding: Self.sample().encoded(), as: UTF8.self)
        #expect(WidgetActivitySnapshot.decode(Data(text.replacingOccurrences(of: #""schema":1"#, with: #""schema":2"#).utf8)) == nil)
        #expect(WidgetActivitySnapshot.decode(Data(text.prefix(40).utf8)) == nil)
        #expect(WidgetActivitySnapshot.decode(Data()) == nil)
    }

    @Test(arguments: [(-1, 0), (0, 1), (86_399, 1), (86_400, 2), (50 * 3_600, 3), (5 * 86_400 - 1, 5)] as [(Int64, Int)])
    func boundariesPassedCountTheDaysSinceTheNextBoundary(offset: Int64, expected: Int) {
        #expect(Self.sample().boundariesPassed(at: 1_795_921_200 + offset) == expected)
    }

    @Test func shiftingMovesTheDaysAndToday() {
        let snapshot = Self.sample()
        let later = snapshot.shifted(by: 5)
        #expect(later.counts.count == 371)
        #expect(later.counts[0..<5].allSatisfy { $0 == 0 })
        #expect(later.counts[5] == snapshot.counts[0])
        #expect(later.counts[370] == snapshot.counts[365])
        // Saturday plus five days is Thursday; 28 November plus five is 3 December.
        #expect(later.today == .init(year: 2026, month: 12, day: 3, weekday: 5))
        #expect(later.nextDayAt == snapshot.nextDayAt + 5 * 86_400)
        #expect(snapshot.shifted(by: 0) == snapshot)
    }

    @Test func shiftingCarriesTheStreakOnlyAsFarAsItLasts() {
        var studiedToday = Self.sample(streak: 23)
        studiedToday.counts[0] = 12
        #expect(studiedToday.shifted(by: 1).streak == 23)
        #expect(studiedToday.shifted(by: 2).streak == 0)
        var notYet = Self.sample(streak: 5)
        notYet.counts[0] = 0
        #expect(notYet.shifted(by: 1).streak == 0)
    }
}
