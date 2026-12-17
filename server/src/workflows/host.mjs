// This process only exists while a server has Workflows enabled. Run the
// author's TypeScript in a fresh module graph, using Node's type stripping.
import { createInterface } from "node:readline";
import { registerHooks } from "node:module";
import { pathToFileURL } from "node:url";

const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
process.stdin.on("end", () => process.exit(0));
const initial = JSON.parse((await lines.next()).value);
const { run, path, source, runtime } = initial;
const { Effect, Schema, Option, Duration, Schedule } = await import(
  "data:text/javascript;base64," + Buffer.from(runtime).toString("base64")
);
const url = pathToFileURL(path).href;
registerHooks({
  load(specifier, context, next) {
    // Pin this run to the exact bytes that were validated for the version.
    if (specifier === url) return { format: "module-typescript", shortCircuit: true, source };
    return next(specifier, context);
  }
});
const output = process.stdout.write.bind(process.stdout);
const emit = (op, data) => output("\nG3:" + JSON.stringify({ op, ...data }) + "\n");
let pending = Promise.resolve();
const call = (op, data) => {
  const task = pending.then(async () => {
    emit(op, data);
    const { value, done } = await lines.next();
    if (done) process.exit(1);
    const response = JSON.parse(value);
    if (response.finish) process.exit(0);
    if (response.error) throw new Error(response.error);
    return response.value;
  });
  pending = task.catch(() => {});
  return task;
};
const request = (op, data) => Effect.promise(() => call(op, data));
const definitions = [];
const workflow = (name, options, body) => {
  if (!name || typeof name !== "string" || typeof body !== "function"
      || !Number.isSafeInteger(options.version) || options.version < 1 || !options.payload)
    throw Error("Specify a workflow name, version, payload schema and body.");
  if (definitions.some(d => d.name === name && d.version === options.version))
    throw Error("Duplicate workflow " + name + " version " + options.version);
  const def = { name, version: options.version, options, body };
  definitions.push(def);
  return def;
};
const names = new Set();
const checked = (schema, value) => schema
  ? Schema.decodeUnknownSync(schema)(schema === Schema.Void && value == null ? undefined : value)
  : value;
const seconds = d => Math.ceil(Duration.toMillis(d) / 1000);
const claim = (name, kind, info, timeout) => {
  if (!name || typeof name !== "string" || names.has(name) || name.startsWith("@pool:"))
    throw Error("Each step needs a unique name. Check " + name);
  names.add(name);
  return request("claim", { name, kind, info, timeout: timeout == null ? null : seconds(timeout) });
};
const finish = (name, value) => request("checkpoint", { name, value });
const step = Effect.fn(function* (name, options, effect) {
  const prior = yield* claim(name, "step");
  if (prior.done) return checked(options.returns, prior.value);
  const value = checked(options.returns, yield* (options.retry ? Effect.retry(effect, options.retry) : effect));
  yield* finish(name, value);
  return value;
});
step.try = (name, options, effect) => step(name, {}, Effect.match(effect, {
  onFailure: e => ({ outcome: "failed", reason: String(e) }),
  onSuccess: v => ({ outcome: "done", value: checked(options.returns, v) })
}));
let current;
const ask = Effect.fn(function* (name, options) {
  const choices = options.choices.map(c => typeof c === "string" ? { value: c } : c);
  if (!choices.length || choices.some(c => !c.value)) throw Error("Add choices for " + name);
  const result = yield* claim(name, "ask", {
    ...options, choices, label: current.options.asks?.[options.kind] ?? "Other"
  }, options.timeout);
  return result.withdrawn ? Option.none() : Option.some(result.value);
});
const wait = Effect.fn(function* (name, options) {
  const result = yield* claim(name, "wait", { channel: options.channel }, options.timeout);
  return result.withdrawn ? Option.none() : Option.some(checked(options.returns, result.value));
});
const sleep = Effect.fn(function* (name, duration) {
  yield* claim(name, "sleep", {}, duration);
});
const agent = Effect.fn(function* (name, options) {
  const { returns, ...info } = options;
  const result = yield* claim(name, "agent", { ...info, structured: !!returns,
    schema: returns ? Schema.toJsonSchemaDocument(returns) : undefined }, options.timeout);
  const { value, thread } = result.value;
  return { value: checked(returns, value), thread };
});
const store = {
  entry(key, schema) {
    const get = Effect.map(request("get", { key }), row =>
      row.found ? Option.some(checked(schema, row.value)) : Option.none());
    const set = value => request("set", { key, value: checked(schema, value) });
    const remove = request("remove", { key });
    return { get, set, delete: remove, update: fn => Effect.gen(function* () {
      while (true) {
        const row = yield* request("get", { key });
        const value = fn(row.found ? Option.some(checked(schema, row.value)) : Option.none());
        const changed = yield* request("compare", { key, row, value:
          value === undefined ? undefined : checked(schema, value) });
        if (changed) return value;
      }
    }) };
  },
  entries(prefix, schema) {
    return Effect.map(request("entries", { prefix }), rows => rows.map(({ key, value }) =>
      ({ key, value: checked(schema, value) })));
  }
};
const G3 = {
  workflow, step, agent, ask, wait, sleep, store,
  title: title => request("metadata", { title }),
  tags: tags => request("metadata", { tags }),
  subject: subject => request("metadata", { subject }),
  stop: reason => request("end", { status: "stopped", reason }),
  skip: reason => request("end", { status: "skipped", reason }),
  every(duration) {
    const interval = seconds(duration);
    if (!(interval >= 60)) throw Error("Use an interval of at least one minute.");
    return { interval };
  },
  daily(time, { weekdays } = {}) {
    if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(time)) throw Error("Use HH:MM for a daily schedule.");
    return { time, weekdays };
  },
  Tick: Schema.Struct({ scheduledAt: Schema.String }),
  start: (handle, payload, { key } = {}) => request("start", { workflow: handle.name, key, payload }),
  signal: ({ runId, wait }, value) => request("signal", { run: runId, wait, value }),
};
Object.assign(globalThis, { G3, T3: G3, Effect, Schema, Option, Duration, Schedule });
try {
  await import(url);
  if (!run) {
    emit("loaded", { definitions: definitions.map(({ name, version, options }) => ({
      name, version, triggers: options.triggers ?? [], limit: options.concurrency,
      delays: (options.resumeAfter ?? ["5 minutes", "20 minutes", "80 minutes"]).map(seconds)
    })) });
  } else {
    current = definitions.find(d => d.name === run.workflow && d.version === run.version);
    if (!current) throw Error("This workflow version is no longer defined.");
    const payload = checked(current.options.payload, run.payload);
    const result = await Effect.runPromise(current.body(payload, { id: run.id }));
    emit("end", { status: "completed", value: checked(current.options.returns, result) });
  }
} catch (error) {
  emit("error", { message: String(error?.message ?? error).slice(0,4000) });
}
process.exitCode = 0;
process.stdout.write("", () => process.exit(0));
