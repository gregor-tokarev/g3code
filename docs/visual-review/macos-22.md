# G3 Code 0.1.0 build 22 for Apple Silicon

Build 22 fixes the repeating horizontal lines on the sidebar. Its only source change since [build 21](macos-21.md) is in the sidebar renderer.

The Mac screenshot showed a bright line every 512 physical pixels. That is the height of one 256-point grain tile on a Retina display. When the GPU blended pixels at the boundary, it could sample outside the image. Both grain textures now have a one-pixel border copied from their opposite edges. The renderer displays only the interior.

## Verification

I used the Mac app’s optional window export to capture both T3 Code and T3 Chat in dark and light modes. The old renderer showed a darker seam in an empty project. The updated renderer showed continuous grain. I also checked a draft with an image attached.

I aligned a 496 × 730 pixel area of the supplied screenshot with the updated dark Mac capture. Of those 730 rows, 728 matched exactly. The row beside the seam differed by at most one color value. The bright line itself dropped from an average channel value of 35.9 to 3.2, matching the surrounding texture.

On Linux at 1× scale the 256 × 1160 sidebar matched the previous version pixel for pixel. I also widened the sidebar and resized the window. Formatting, Clippy and the source manifest checks passed.

I verified the disk image, mounted it read-only and verified the ad hoc signature before and after copying the app into a temporary directory on the macOS host. I launched the copy through Launch Services, checked the saved draft through the desktop socket and quit. The production app has window export disabled. The DMG downloaded on the macOS host matched the packaged image byte for byte. The app has no Apple notarization.

The disk image is `G3-Code-0.1.0-22-macos-arm64.dmg`. Its SHA-256 is `e826217efa56251c042037b375d92a975e006f8638c3bf86c3d47f11ddf91088`.
