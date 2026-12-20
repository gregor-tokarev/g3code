# G3 Code privacy and product analytics

G3 Code sends usage statistics to the project's own PostHog EU project at `eu.i.posthog.com`. This starts when the G3 server starts, including an embedded desktop or CLI server. To opt out **before the first launch**, set `DO_NOT_TRACK=1` in the environment that starts G3. Restart existing processes after changing it.

```sh
export DO_NOT_TRACK=1
g3code
```

For a remote or shared server, set it on the server too. A desktop launched from a system menu needs the setting in its launch environment. A G3 client that opts out tells a compatible server on its first command. The server then drops pending analytics and stops collecting for everyone until restart. This cannot recall events sent before the client connected.

G3 also honors `G3_TELEMETRY_ENABLED=false`, `G3CODE_TELEMETRY_ENABLED=false` and `T3CODE_TELEMETRY_ENABLED=false`. A negative setting wins over an explicit enable. CI runners default to off. When off at startup, the server creates no analytics identifier or sender.

## What leaves the machine

G3 hashes a random ID stored in the profile's `anonymous-id` file to count installations across launches. A separate hash derived from the desktop profile identifies a connecting device. These pseudonymous identifiers can associate activity across sessions. G3 disables PostHog person profiles and geolocation. As with any HTTPS request, the receiving service sees the network address.

Each event includes a random event ID, timestamp, installation hash, OS, architecture, build version and channel, server mode and, on WSL, a recognized distribution family or `other`. Client events can include surface, version, OS, device type and connection method. G3 sends no prompts, responses, command lines, filenames, paths, project or thread IDs, account IDs, credentials, error messages or environment variable contents. Custom models are grouped by driver. This policy describes product analytics only. Providers, integrations and update checks make their own requests.

## Event inventory

The reference is [T3 Code at 6913a54](https://github.com/pingdotgg/t3code/tree/6913a54fda9b8791b34d48801b102534bce4fce6/apps/server/src/telemetry). G3 follows that version's product events. Machine resource gauges, logs and optional OpenTelemetry exports are separate.

| Event | When and what G3 measures |
| --- | --- |
| `server.boot.heartbeat` | Server start, project and thread counts |
| `install.owner_observed` | Each distinct desktop device once per server process, with the hashed device ID and observation source |
| `client.thread.started` | Successful new thread command, including drafts, with the checkout strategy selected at creation |
| `client.turn.requested` | Accepted client submission, direct steering message or redirect, including queued messages |
| `feature.used` | Feature name and, when available, a fixed option and surface |
| `provider.turn.completed` | Agent, catalog model or custom group, effort, service tier, modes, origin, elapsed milliseconds, outcome and usage coverage |
| `provider.request.completed` | The same work viewed by request, including request kind and number of turns. Codex goal continuations count as separate turns within one request. Sum tokens from only one event family. |
| `mcp.tool.invoked` | Built-in handoffs and failed tool calls, with tool name, outcome, duration and available caller, target and delegation settings |
| `mcp.delegated_task.finished` | Final task status, caller and target drivers and model groups, cross-provider flag and elapsed seconds |
| `chatgpt.auth.started`, `chatgpt.auth.completed` | Browser sign-in through the Codex setup flow, including outcome and elapsed milliseconds. API key entry is excluded. |

Reported token counters cover input, output, cache reads, cache writes and available reasoning tokens. Cache tokens can overlap input, and reasoning tokens can overlap output. Missing usage is marked unavailable. G3 uses the counts the provider adapters expose. It does not infer native child usage, model reroutes, extra billing counters, account counts or authentication failure stages.

Feature events cover thread organization, forks, rewinds, provider and mode changes on submission, queue edits and steering, interrupts, terminals, preview and device panels, editor launches, shortcut changes, worktrees, Git actions, pull request links and actions, scheduling, history imports, cloning and publishing. Desktop-only actions are observed on the embedded desktop.

G3 has no T3 Connect identity, primary ChatGPT profile transfer (`chatgpt.transfer.started` and `chatgpt.transfer.completed`), or T3 feedback store (`agent.feedback`). The Codex feedback command is separate. G3 does not fabricate those events, mobile or browser dimensions, or feature variants without matching commands such as guest messages, guest shares, merge-back, pull request watching, review submission, comments and source control sign-in.

## Delivery and builds

The server keeps up to 1,000 events in memory. It sends batches of up to 20 every ten seconds, backs off after network failures and gives a normal shutdown up to one second to flush. Events can be lost on exit or offline. No analytics backlog is written to disk.

The repository's Cargo configuration supplies a public ingestion token and host. Forks can override `G3_POSTHOG_PROJECT_TOKEN` and `G3_POSTHOG_HOST` at build time. An empty token disables delivery. Debug builds report `dev` and release builds report `stable`. Only stable builds appear on the usage dashboard.
