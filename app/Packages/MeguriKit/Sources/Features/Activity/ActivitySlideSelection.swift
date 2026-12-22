/// A slide retains its last day through gaps, outside points and recognizer cancellation.
public nonisolated struct ActivitySlideSelection: Sendable {
    private var lastDay: Int?

    public init() {}

    public mutating func changed(_ day: Int?, current: Int?) -> Int? {
        lastDay = day ?? lastDay ?? current
        return lastDay
    }

    /// Ending and cancellation both pin the last day, then forget this gesture's state.
    public mutating func finish(_ day: Int? = nil, current: Int?) -> Int? {
        let result = changed(day, current: current)
        lastDay = nil
        return result
    }
}
