// Renders the SVG concepts and lays them out on one sheet, large and small.
import AppKit

// Arguments: the sheet's file name, then pairs of icon file and label.
let arguments = Array(CommandLine.arguments.dropFirst())
let names = stride(from: 1, to: arguments.count - 1, by: 2).map { (arguments[$0], arguments[$0 + 1]) }
let icons = names.map { NSImage(contentsOfFile: "\($0.0).svg")! }
let width = 1600, height = 900
let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)

// Coordinates below are from the top, AppKit's from the bottom.
func box(_ x: Int, _ y: Int, _ w: Int, _ h: Int) -> NSRect { NSRect(x: x, y: height - y - h, width: w, height: h) }
func fill(_ colour: NSColor, _ r: NSRect) { colour.setFill(); r.fill() }
func label(_ text: String, _ x: Int, _ y: Int, _ size: CGFloat, _ colour: NSColor) {
    let attributes: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: size, weight: .medium), .foregroundColor: colour]
    (text as NSString).draw(at: NSPoint(x: x, y: height - y - Int(size) - 6), withAttributes: attributes)
}

let dark = NSColor(white: 0.13, alpha: 1), light = NSColor(white: 0.92, alpha: 1)
fill(dark, box(0, 0, width, 560))
fill(light, box(0, 560, width, 340))
for (i, icon) in icons.enumerated() {
    let column = width / names.count
    let x = i * column + (column - 320) / 2
    icon.draw(in: box(x + 10, 30, 300, 300))
    label(names[i].1, x + 40, 345, 24, .white)
    label("small sizes", x + 40, 395, 15, NSColor(white: 0.6, alpha: 1))
    var at = x + 30
    for side in [96, 48, 32, 20] {
        icon.draw(in: box(at, 530 - side, side, side))
        at += side + 16
    }
    icon.draw(in: box(x + 70, 590, 180, 180))
    at = x + 70
    for side in [64, 32, 20] {
        icon.draw(in: box(at, 870 - side, side, side))
        at += side + 24
    }
}
try! bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: arguments[0]))
