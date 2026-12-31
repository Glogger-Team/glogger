#!/usr/bin/env node
// JSON bridge over parse.js for Python tooling: stdin board text -> stdout JSON.
//   node parse-cli.mjs          -> parseBoard(text) as JSON
//   node parse-cli.mjs --fix D  -> {"text": withTitleDate(text, D)} (null = no change)
import { readFileSync } from "node:fs";
import { parseBoard, withTitleDate } from "./parse.js";

const args = process.argv.slice(2);
const text = readFileSync(0, "utf8");
let result;
if (args.includes("--fix")) {
  const at = args.indexOf("--fix");
  const date = args[at + 1] || "";
  result = { text: withTitleDate(text, date) };
} else {
  result = parseBoard(text);
}
process.stdout.write(JSON.stringify(result));
