#!/bin/bash
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
setdir="$tmp/AppIcon.iconset"
mkdir "$setdir"

# AppKit supports SVG on both the release runner and newer SDKs. Use a
# bitmap context to make the output independent of the display scale.
xcrun swift - "$root/assets/icon.svg" "$setdir" <<'SWIFT'
import AppKit
let icon = NSImage(contentsOfFile: CommandLine.arguments[1])!
let dir = URL(fileURLWithPath: CommandLine.arguments[2])
for points in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let side = points * scale
        let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side,
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.saveGraphicsState()
        let context = NSGraphicsContext(bitmapImageRep: bitmap)!
        NSGraphicsContext.current = context
        let ratio = CGFloat(side) / 1024
        context.cgContext.setShadow(offset: CGSize(width: 0, height: -12 * ratio),
            blur: 24 * ratio, color: NSColor.black.withAlphaComponent(0.32).cgColor)
        icon.draw(in: NSRect(x: 100 * ratio, y: 100 * ratio, width: 824 * ratio, height: 824 * ratio))
        NSGraphicsContext.restoreGraphicsState()
        let suffix = scale == 2 ? "@2x" : ""
        let file = dir.appendingPathComponent("icon_\(points)x\(points)\(suffix).png")
        try bitmap.representation(using: .png, properties: [:])!.write(to: file)
    }
}
SWIFT
iconutil -c icns "$setdir" -o "${1:-AppIcon.icns}"
