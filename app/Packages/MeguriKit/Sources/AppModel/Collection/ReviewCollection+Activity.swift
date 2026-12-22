import CoreBridge
import Foundation

extension ReviewCollection {
    public var heatmapShowInBrowse: ((ActivityScope, Int, ActivityDays) -> Void)? {
        guard deckImportBrowseAvailable else { return nil }
        let expected = generation
        return { [weak self] scope, daysAgo, days in
            guard let self else { return }
            let intent = self.navigation.intentRevision
            Task { [weak self] in
                guard let self, let ids = await self.activity.dayCards(scope: scope, daysAgo: daysAgo, days: days),
                      !ids.isEmpty, self.generation == expected, self.deckImportBrowseAvailable,
                      self.navigation.intentRevision == intent, self.review == nil, self.navigation.review == nil,
                      self.navigation.sheet == nil, self.browseReadable else { return }
                var calendar = Calendar(identifier: .gregorian)
                calendar.timeZone = .gmt
                guard let today = calendar.date(from: DateComponents(year: days.today.year, month: days.today.month, day: days.today.day)),
                      let date = calendar.date(byAdding: .day, value: -daysAgo, to: today) else { return }
                self.navigation.showActivityInBrowse(cardIDs: ids, date: date)
            }
        }
    }
}
