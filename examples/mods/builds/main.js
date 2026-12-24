// Builds, an example Mod: the newest GitHub Actions runs of a public repository.
//
// Shows using the internet, links, a row in the Blob while something runs, and a peek when it ends. Needs Node 18 or
// later in Program Files, and no packages.
"use strict";

const readline = require("node:readline");

/** GitHub allows 60 requests an hour without signing in. */
const EVERY = 2 * 60 * 1000;

let repository = "";
let timer;
/** Runs seen running, by id, to tell when one has ended. */
let running = new Set();

const say = (message) => process.stdout.write(JSON.stringify(message) + "\n");
const icon = (code, tone = "normal") => ({ type: "icon", icon: code, tone });
const row = (...children) => ({ type: "row", children });
const muted = (text) => ({ type: "text", text, tone: "muted" });

/** A run's icon: under way, good, or bad. */
function sign(run) {
  if (run.status !== "completed") return icon("E895", "accent");
  return run.conclusion === "success" ? icon("E73E", "accent") : icon("E711", "warning");
}

function age(time) {
  const minutes = Math.max(0, Math.round((Date.now() - new Date(time)) / 60000));
  if (minutes < 60) return `${minutes} min`;
  return minutes < 48 * 60 ? `${Math.round(minutes / 60)} h` : `${Math.round(minutes / 1440)} days`;
}

/** What is wrong, in place of the runs. */
function problem(text) {
  say({
    type: "look",
    closed: row(icon("E7BA", "warning"), "Builds"),
    tooltip: text,
    live: null,
    tile: { icon: "E930", title: "Builds", line: text.slice(0, 60), idle: true },
    open: {
      type: "column",
      children: [
        { type: "text", text: "Builds", heading: true, size: "subtitle" },
        { type: "text", text, tone: "muted", max_width: 340 },
        { type: "button", id: "again", content: "Try again" },
      ],
    },
  });
}

async function look() {
  clearTimeout(timer);
  timer = setTimeout(look, EVERY);
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository)) {
    return problem('Set options = { repository = "owner/name" }');
  }
  let runs;
  try {
    const answer = await fetch(`https://api.github.com/repos/${repository}/actions/runs?per_page=6`, {
      headers: { "User-Agent": "mochi-mod-builds", Accept: "application/vnd.github+json" },
      signal: AbortSignal.timeout(15000),
    });
    if (!answer.ok) return problem(`GitHub answered ${answer.status}`);
    runs = (await answer.json()).workflow_runs;
  } catch (error) {
    console.error(error);
    return problem("GitHub cannot be reached");
  }
  if (runs.length === 0) return problem("There are no runs yet");

  const now = runs.filter((run) => run.status !== "completed");
  for (const run of runs) {
    if (run.status === "completed" && running.has(run.id)) {
      const bad = run.conclusion !== "success";
      say({ type: "peek", look: row(sign(run), `${run.name}: ${run.conclusion}`), level: bad ? "alert" : "running" });
    }
  }
  running = new Set(now.map((run) => run.id));
  say({
    type: "look",
    closed: row(sign(runs[0]), runs[0].head_branch ?? runs[0].name),
    tooltip: `${repository}: ${runs[0].display_title}`.slice(0, 200),
    live: now.length ? { look: row(icon("E895", "accent"), { type: "text", text: now[0].name, max_width: 150 }) } : null,
    tile: { icon: "E930", title: "Builds", note: age(runs[0].created_at), line: runs[0].display_title.slice(0, 60) },
    open: {
      type: "column",
      children: [
        row({ type: "text", text: "Builds", heading: true, size: "subtitle" }, muted(repository)),
        ...runs.map((run) => ({
          type: "button",
          link: run.html_url,
          label: `${run.display_title}, open on GitHub`.slice(0, 200),
          content: row(sign(run), { type: "text", text: run.display_title, max_width: 230 }, muted(age(run.created_at))),
        })),
        { type: "button", id: "again", content: "Look now" },
      ],
    },
  });
}

readline.createInterface({ input: process.stdin }).on("line", (line) => {
  const message = JSON.parse(line);
  switch (message.type) {
    case "hello":
      repository = String(message.options.repository ?? "");
      say({ type: "ready", protocol: 1 });
      look();
      break;
    case "press":
      look();
      break;
    case "command":
      if (message.name === "refresh") look();
      break;
    case "ping":
      say({ type: "pong", n: message.n });
      break;
    case "error":
      console.error("Mochi said:", message.message);
      break;
    case "stop":
      process.exit(0);
  }
  // Anything else is from a later version of Mochi, or not for this Mod.
});
