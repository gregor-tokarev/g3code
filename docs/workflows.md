# Workflows

Workflows let the server run a trusted TypeScript program, pause for an answer, and resume later. A workflow can execute commands and access files as the user running the server. Review the files in the configured folder before enabling this feature. The server loads modules to discover definitions, so top-level code runs even before you start a run.

## Getting started

Install Node.js 24 or newer on the machine running the server. If G3 cannot find it, set `G3_NODE` to the full path of the Node executable before launching the desktop or server. The executable includes Effect 4.2.0. Use the global `G3` object for workflow helpers. Existing scripts can still use `T3` as an alias.

1. Turn on **Workflows** under **Settings → Labs**.
2. Search the command palette for **Open workflows** and press Enter.
3. Open **Definitions**, add a file called `decision.ts`, and save the following example. It records your decision without publishing or sending anything.

```ts
const { workflow, title, ask, stop } = G3;

export default workflow(
  "decision",
  { version: 1, payload: Schema.Struct({ name: Schema.String }) },
  Effect.fn(function* ({ name }) {
    yield* title(`Review ${name}`);
    const answer = yield* ask("review", {
      title: `Approve ${name}?`,
      choices: ["Approve", { value: "Hold", requireReason: true }],
    });
    if (Option.isNone(answer)) return yield* stop("No answer");
    return answer.value.choice;
  }),
);
```

With the desktop open on this computer, run the following in a terminal. Use the same `G3_HOME` for the CLI as the desktop.

```sh
g3code workflow start decision --input '{"name":"May"}' --key may
g3code workflow questions
```

Choose **Approve** or **Hold** in the **Needs you** tab. For **Hold**, enter a reason and confirm. **All runs** shows the result. Use a new key for a new run. Reusing a key for the same workflow returns the existing run.

Use J and K to move between waiting questions. Press a number to select a choice and Enter to confirm. R focuses the reason field. With a choice selected, Ctrl+Enter (Command+Enter on macOS) sends the reason with that choice.

## Running a local agent

With Codex enabled, save this as `word.ts`. Replace the model and reasoning effort with ones your provider supports.

```ts
const { workflow, title, agent } = G3;

export default workflow(
  "word",
  { version: 1, payload: Schema.Struct({ project: Schema.String }) },
  Effect.fn(function* ({ project }) {
    yield* title("One word");
    const answer = yield* agent("reply", {
      project,
      title: "One word",
      runtimeMode: "approval-required",
      model: {
        instanceId: "codex",
        model: "gpt-6.3-astra",
        options: [{ id: "reasoningEffort", value: "low" }],
      },
      brief: "Reply with exactly Ready and nothing else. No tools, no file changes.",
    });
    return answer.value;
  }),
);
```

Use the absolute path of a local project you trust. This sends the prompt to the provider.

```sh
g3code workflow start word --key first --input '{"project":"/absolute/checkout"}'
```

Open **All runs** and select **One word**. Choose **Watch live** during the step or click **reply → Transcript** after it finishes. Press Esc to return to the run.

Omit `model` to use a saved default from **Settings → Threads**. If the project has no default, the step pauses. Set a model in the definition, save, and click **Resume** to retry the step.

## Where runs live

- The desktop uses a private local socket. With a standalone server use the CLI's global `--connect` option. The server must stay running for work, retries, and schedules to advance.
- Definitions live in `$G3_HOME/workflows`. The default is `~/.g3code/workflows`. An absolute `G3_WORKFLOWS` path overrides the folder. Keep this private and separate from untrusted checkouts. On Unix the server owner must own the folder and files. Group and other write access must be off. **Definitions** shows a warning if those permissions need attention.
- Source files may use the extensions `.ts`, `.mts`, `.js`, and `.mjs`. A single file can contain up to 2,000,000 bytes. Node strips TypeScript types, so use erasable TypeScript syntax.
- Runs, checkpoint values, answers, and the shared key-value store are written as plain JSON in `$G3_HOME/workflow-runs.json`. The journal has a 32 MiB limit. Keep credentials out of run inputs and results.
- Give each step in a run a unique stable name. A resume replays the program and reuses completed checkpoints. Put side effects inside steps and make them safe to repeat if the process stops before a result reaches disk.

## Permissions and limits

On a paired connection, viewing runs and reading definitions require file read access. Answering, cancelling and resuming use the Operate permission. Changing definitions, starting runs, and accessing the shared store require terminal use. Enabling or disabling the feature also requires Settings.

The runtime supports local workflows, scheduled intervals and daily triggers, durable steps, questions, waits, sleeps, and a shared store. It uses its own journal and protocol. It does not implement the full upstream TypeScript API. Examples of missing features include remote webhook triggers, buffered channels, transactions, and the `within`, `invoke`, `onEnd`, and `signalAll` helpers. Agent steps are experimental and limited to local project roots.
