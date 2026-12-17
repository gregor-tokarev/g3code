# Effect runtime for workflow files

Only explicitly enabled TypeScript workflows use this library. The server sends it to a separate Node process. No package manager, runtime installation, or network access is needed at launch. The Rust server and desktop embed the same asset on macOS and Linux.

To rebuild with Bun 1.4.5 in this directory, run `npm ci --ignore-scripts` followed by `bun build entry.mjs --target=node --format=esm --minify --outfile runtime.mjs`. The lock file pins the upstream Effect version. The dependency is distributed under the accompanying MIT license.
