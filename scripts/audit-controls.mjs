// Static audit of raw form controls: lists the ones nothing in their file's <style> (or the
// global `.btn` / `.tick-box` rules) gives a look to. Used by frontend/src/lib/controls.test.ts.
import fs from "node:fs";
import path from "node:path";
import { parse } from "svelte/compiler";

const TAGS = ["button", "select", "input", "textarea"];
const GLOBAL_CLASSES = new Set(["tick-box"]);

function walk(dir, out = []) {
  for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, out);
    else if (p.endsWith(".svelte")) out.push(p);
  }
  return out;
}

function* controls(node) {
  if (!node || typeof node !== "object") return;
  if (node.type === "RegularElement" && TAGS.includes(node.name)) yield node;
  for (const child of Object.values(node)) yield* controls(child);
}

function addNames(classes, text) {
  for (const name of text.split(/\s+/)) if (/^[\w-]+$/.test(name)) classes.add(name);
}

function addClasses(classes, value) {
  if (!value) return;
  if (Array.isArray(value)) {
    const text = value.map((part) => part.type === "Text" ? part.data : "{}").join("");
    addNames(classes, text);
  } else if (value.type === "ExpressionTag") {
    addClasses(classes, value.expression);
  } else if (value.type === "ArrayExpression") {
    for (const part of value.elements) addClasses(classes, part);
  } else if (value.type === "ObjectExpression") {
    for (const prop of value.properties) {
      if (prop.type === "Property" && !prop.computed) classes.add(prop.key.name ?? prop.key.value);
    }
  } else if (value.type === "Literal" && typeof value.value === "string") {
    addNames(classes, value.value);
  }
}

/** Where each control kind may be written raw: the shared component that owns it. */
export const OWNERS = { search: ["components/common/FilterField.svelte"], select: ["components/common/Select.svelte"], checkbox: ["components/common/Checkbox.svelte", "components/common/SwitchRow.svelte"], radio: ["components/common/Radio.svelte", "components/common/OptionCard.svelte", "components/common/Segmented.svelte"] };

export function audit(root) {
  const found = [];
  for (const file of walk(root)) {
    const src = fs.readFileSync(file, "utf8");
    if (!TAGS.some((tag) => src.includes("<" + tag))) continue;
    const style = (src.match(/<style[^>]*>([\s\S]*?)<\/style>/) ?? [, ""])[1];
    const selectors = [...style.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/([^{}]+)\{/g)].map((m) => m[1]);
    const markup = src.replace(/<style[\s\S]*?<\/style>/, "").replace(/<script[\s\S]*?<\/script>/g, "");
    for (const node of controls(parse(src, { modern: true }).fragment)) {
      const tag = node.name;
      const attr = (name) => node.attributes.find((a) => a.type === "Attribute" && a.name === name);
      const classes = new Set();
      addClasses(classes, attr("class")?.value);
      const type = attr("type")?.value[0]?.data ?? "";
      const id = attr("id")?.value[0]?.data;
      const line = src.slice(0, node.start).split("\n").length;
      const tagSel = new RegExp(String.raw`(^|[\s>+~,)])${tag}\b`);
      // Global looks: app.css styles every range; Dialog.svelte styles text-like inputs inside it.
      const inDialog = /<(Dialog|TemplateDialog)/.test(markup) && ["text", "search", "password", "number", "email"].includes(type);
      const styled =
        type === "range" ||
        inDialog ||
        [...classes].some((c) => GLOBAL_CLASSES.has(c) || selectors.some((s) => s.includes("." + c))) ||
        selectors.some((s) => tagSel.test(s.trim()) || tagSel.test(s)) ||
        !!id && selectors.some((s) => s.includes("#" + id));
      // `.btn` is the global push button in app.css.
      const btnGlobal = classes.has("btn");
      found.push({ file: path.relative(root, file).replaceAll("\\", "/"), line, tag, type, classes: [...classes], styled: styled || btnGlobal, btnGlobal });
    }
  }
  return found;
}

if (process.argv[1] && import.meta.url.endsWith(path.basename(process.argv[1]))) {
  const all = audit(path.resolve("frontend/src"));
  for (const f of all.filter((x) => !x.styled)) console.log(`${f.file}:${f.line} <${f.tag}${f.type ? " " + f.type : ""}> ${f.classes.join(".")}`);
  console.log(`${all.length} controls, ${all.filter((x) => !x.styled).length} unstyled`);
}
