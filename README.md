<p align="center">
  <img src="assets/icon.svg" width="128" alt="G3 Code icon">
</p>

<h1 align="center">G3 Code</h1>

<p align="center"><a href="https://github.com/pingdotgg/t3code">T3 Code</a>, rebuilt in Rust. An unofficial native port for macOS and Linux.</p>

https://github.com/user-attachments/assets/b7eacd78-88d0-4231-aa46-709835f2fdb7

<p align="center">
  <a href="https://github.com/gregor-tokarev/g3code/releases/latest">Download</a>
  ·
  <a href="benchmarks/README.md">Benchmarks</a>
  ·
  <a href="docs/workflows.md">Workflows guide</a>
  ·
  <a href="https://github.com/gregor-tokarev/g3code/issues">Feedback &amp; ideas</a>
</p>

G3 Code is a partial port with its own storage. It can't share accounts or
data with T3 Code.

## Benchmarks

| On Linux | T3 Code | G3 Code | Difference |
| --- | ---: | ---: | ---: |
| Launch, until everything is drawn | 2.68 s | **0.19 s** | 14× faster |
| Response to a shortcut | 51 ms | **19 ms** | 2.7× faster |
| Memory when idle | 596 MiB | **101 MiB** | 5.9× less |
| Download (.deb) | 225 MB | **34 MB** | 6.6× smaller |

Medians for T3 Code 0.1.17 and G3 Code 0.1.15 on a Ryzen 5 7430U with Radeon graphics.
