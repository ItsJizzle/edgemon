// Turns assets/icon.svg into the PNG and Mac icon files the app ships with.
// Run from the project folder: swift design/icons/export.swift
import AppKit

let icon = NSImage(contentsOfFile: "assets/icon.svg")!

func png(_ side: Int, to path: String) {
    let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    icon.draw(in: NSRect(x: 0, y: 0, width: side, height: side))
    try! bitmap.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: path))
}

png(512, to: "assets/icon.png")
let set = NSTemporaryDirectory() + "EdgeMon.iconset"
try! FileManager.default.createDirectory(atPath: set, withIntermediateDirectories: true)
for side in [16, 32, 128, 256, 512] {
    png(side, to: "\(set)/icon_\(side)x\(side).png")
    png(side * 2, to: "\(set)/icon_\(side)x\(side)@2x.png")
}
let pack = Process()
pack.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
pack.arguments = ["-c", "icns", set, "-o", "assets/EdgeMon.icns"]
try! pack.run()
pack.waitUntilExit()
try! FileManager.default.removeItem(atPath: set)
exit(pack.terminationStatus)
