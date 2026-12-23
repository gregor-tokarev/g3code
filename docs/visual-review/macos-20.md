# G3 Code 0.1.0 build 20 for Apple Silicon

The disk image is `G3-Code-0.1.0-20-macos-arm64.dmg`. Its SHA-256 is `f59e2c2ac33e7862705feb9c6d27834e4dfd918c949613b485c957c71b5c4010`. Open it and drag G3 Code to Applications. The app is ad hoc signed and has no Apple notarization. macOS may ask for approval on first launch.

## macOS verification

I built the desktop and server on macOS 27.0 arm64 from the 516-file manifest for build 411. The optional Linux server bundled for remote connections is the build 408 executable. Its source, Cargo manifests and lockfile were unchanged. The Mac compiler reported eight deprecation warnings for timebase APIs.

The first image added Finder metadata that broke strict signature validation. I discarded that image and rebuilt it without the option to hide extensions. The distributed image passed disk verification. I mounted it read-only and checked the Applications link, Finder layout and signatures. I copied the app to a temporary folder, verified its signature again, compared the files and ejected the volume.

I launched the copy through Launch Services with a disposable data directory. The app opened an 1100 × 726 window. Its desktop socket answered a status request. I added Cedar Project through the bundled CLI, quit, reopened the app and confirmed the same folder appeared in the running server's project list. I closed the temporary copy. The DMG in Downloads has the same checksum as the copy on the Linux test machine.

Accessibility and screen recording were unavailable. A separate build with window export enabled rendered the welcome screen at 2200 × 1452. Mac pointer, keyboard, installation over an older version, quarantine behavior and performance remain unverified.

## Linux comparison

I checked the narrow sidebar beside T3 Code 0.1.15. After one wheel step the same row and hint appeared beneath the pointer. I collapsed and reopened Settled, scrolled back, switched to the light theme and returned to System. The Threads picker opened above the button and filtering for `sol` produced four choices in both apps. The new background tiles use the procedural grain from upstream CSS. Search, titlebar, composer and prompt spacing also changed.

Focus outlines, window controls, settings defaults and some other UI details still differ. The [coverage report](../coverage.md) lists functional differences. Earlier measurements cover build 408 on Linux. This Mac image has no new performance claim.
