#!/usr/bin/env swift
// Draws Metron's app icon and writes every AppIcon size into the asset
// catalog. Run from the repository root:
//
//     swift scripts/make-icon.swift
//
// The motif: two groups of core bars (one per tier, in the tier colours the
// app's graphs use) under a thin gauge arc, on a dark rounded square that
// follows the macOS icon grid (an 824 pt body on a 1024 pt canvas).

import AppKit

let output = CommandLine.arguments.dropFirst().first
    ?? "apple/Metron/Assets.xcassets/AppIcon.appiconset"

func color(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat(hex >> 16 & 0xFF) / 255,
        green: CGFloat(hex >> 8 & 0xFF) / 255,
        blue: CGFloat(hex & 0xFF) / 255,
        alpha: alpha
    )
}

/// Draws the icon into a 1024 × 1024 coordinate space (origin bottom left).
func draw(_ ctx: CGContext) {
    let body = CGRect(x: 100, y: 100, width: 824, height: 824)
    let shape = CGPath(roundedRect: body, cornerWidth: 185, cornerHeight: 185, transform: nil)

    // Drop shadow, then the dark gradient body.
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -12), blur: 28, color: color(0x000000, 0.35))
    ctx.addPath(shape)
    ctx.setFillColor(color(0x0E131C))
    ctx.fillPath()
    ctx.restoreGState()

    ctx.saveGState()
    ctx.addPath(shape)
    ctx.clip()
    let gradient = CGGradient(
        colorsSpace: CGColorSpace(name: CGColorSpace.sRGB),
        colors: [color(0x283246), color(0x0C1018)] as CFArray,
        locations: [0, 1]
    )!
    ctx.drawLinearGradient(
        gradient, start: CGPoint(x: 512, y: 924), end: CGPoint(x: 512, y: 100), options: []
    )

    // Gauge arc: a faint full track and a brighter partial reading.
    let centre = CGPoint(x: 512, y: 440)
    let radius: CGFloat = 300
    let from = CGFloat.pi * 0.86, to = CGFloat.pi * 0.14
    ctx.setLineCap(.round)
    ctx.setLineWidth(22)
    ctx.setStrokeColor(color(0xFFFFFF, 0.12))
    ctx.addArc(center: centre, radius: radius, startAngle: from, endAngle: to, clockwise: true)
    ctx.strokePath()
    ctx.setStrokeColor(color(0xF2F4F8, 0.85))
    ctx.addArc(center: centre, radius: radius, startAngle: from, endAngle: CGFloat.pi * 0.38, clockwise: true)
    ctx.strokePath()

    // Core bars: a short tier group and a longer one, heights like a busy
    // moment on a real machine.
    let baseY: CGFloat = 250
    let barWidth: CGFloat = 44
    let gap: CGFloat = 20
    let groupGap: CGFloat = 56
    let tiers: [(color: UInt32, heights: [CGFloat])] = [
        (0xFF5A4E, [0.92, 0.70, 0.98, 0.55]),        // red, as the first tier in the graphs
        (0x3D8BFF, [0.38, 0.62, 0.25, 0.48, 0.30]),  // blue, as the second
    ]
    let maxHeight: CGFloat = 280
    let count = CGFloat(tiers.reduce(0) { $0 + $1.heights.count })
    let total = count * barWidth + (count - CGFloat(tiers.count)) * gap + CGFloat(tiers.count - 1) * groupGap
    var x = 512 - total / 2
    for tier in tiers {
        for h in tier.heights {
            // A dim full-height track behind each bar.
            let track = CGRect(x: x, y: baseY, width: barWidth, height: maxHeight)
            ctx.addPath(CGPath(roundedRect: track, cornerWidth: 12, cornerHeight: 12, transform: nil))
            ctx.setFillColor(color(0xFFFFFF, 0.06))
            ctx.fillPath()
            let bar = CGRect(x: x, y: baseY, width: barWidth, height: maxHeight * h)
            ctx.addPath(CGPath(roundedRect: bar, cornerWidth: 12, cornerHeight: 12, transform: nil))
            ctx.setFillColor(color(tier.color))
            ctx.fillPath()
            x += barWidth + gap
        }
        x += groupGap - gap
    }
    ctx.restoreGState()

    // A hairline edge so the icon holds up on dark backgrounds.
    ctx.addPath(shape)
    ctx.setLineWidth(2)
    ctx.setStrokeColor(color(0xFFFFFF, 0.10))
    ctx.strokePath()
}

func png(pixels: Int) -> Data {
    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    )!
    let context = NSGraphicsContext(bitmapImageRep: rep)!
    let ctx = context.cgContext
    ctx.interpolationQuality = .high
    ctx.scaleBy(x: CGFloat(pixels) / 1024, y: CGFloat(pixels) / 1024)
    draw(ctx)
    context.flushGraphics()
    return rep.representation(using: .png, properties: [:])!
}

let fm = FileManager.default
try fm.createDirectory(atPath: output, withIntermediateDirectories: true)

var images: [[String: String]] = []
for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let name = "icon_\(points)x\(points)\(scale == 2 ? "@2x" : "").png"
        try png(pixels: points * scale).write(to: URL(fileURLWithPath: "\(output)/\(name)"))
        images.append([
            "filename": name, "idiom": "mac",
            "scale": "\(scale)x", "size": "\(points)x\(points)",
        ])
    }
}

let info = ["author": "xcode", "version": 1] as [String: Any]
let contents: [String: Any] = ["images": images, "info": info]
let json = try JSONSerialization.data(withJSONObject: contents, options: [.prettyPrinted, .sortedKeys])
try json.write(to: URL(fileURLWithPath: "\(output)/Contents.json"))

// The catalog itself needs a Contents.json too.
let catalog = (output as NSString).deletingLastPathComponent
let catalogJSON = try JSONSerialization.data(withJSONObject: ["info": info], options: [.prettyPrinted, .sortedKeys])
try catalogJSON.write(to: URL(fileURLWithPath: "\(catalog)/Contents.json"))

print("wrote \(images.count) icons to \(output)")
