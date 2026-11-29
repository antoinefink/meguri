import CoreGraphics

/// Where drawing starts in an element's screenshot, for checks that compare
/// what is drawn rather than accessibility frames (a control's frame can start
/// on an edge while its title is drawn a few points in).
enum InkScan {
    /// The first pixel column, from the left, holding a pixel that differs
    /// clearly from the background (the top-left pixel); nil when none does.
    static func firstColumn(_ image: CGImage, threshold: Int = 48) -> Int? {
        let width = image.width, height = image.height
        guard width > 0, height > 0 else { return nil }
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        let drawn = pixels.withUnsafeMutableBytes { buffer -> Bool in
            guard let context = CGContext(data: buffer.baseAddress, width: width, height: height, bitsPerComponent: 8,
                                          bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
                                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return false }
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        guard drawn else { return nil }
        let background = Array(pixels[0..<3])
        for x in 0..<width {
            for y in 0..<height {
                let offset = (y * width + x) * 4
                let difference = (0..<3).map { abs(Int(pixels[offset + $0]) - Int(background[$0])) }.max() ?? 0
                if difference > threshold { return x }
            }
        }
        return nil
    }
}
