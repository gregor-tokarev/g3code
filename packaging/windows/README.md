# Windows distribution

The desktop and server need a Windows port before a release job can build them.

* `server/src/browser.rs` unconditionally uses Unix socket pairs, `nix::libc`, `fcntl` and `dup2` to pass Chromium's private debugging pipe on file descriptors 3 and 4. Windows needs inherited pipe handles and equivalent isolation. The desktop's browser host consumes this transport.
* `src/ui/settings/cli_command.rs` imports Unix file permissions and symlinks unconditionally and installs aliases through shell startup files. A Windows installer needs a PATH and command registration strategy.
* The authenticated local CLI and SSH transport in `server/src/transport/local.rs` and `src/client.rs` is Unix-only. A Windows equivalent needs owner-checked named pipes. Workflow cancellation in `server/src/workflows/runner.rs` uses Unix process groups and needs process-tree termination on Windows.

After porting these paths, add the Windows update target and an installer that registers the g3code URL scheme.
