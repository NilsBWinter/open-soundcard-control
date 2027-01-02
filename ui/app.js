// The page is built from the snapshot the Rust side sends. There is nothing
// card-specific here: sections, groups and features all come from the catalog.

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);

/** Creates an element; `on*` props are listeners, others are attributes. */
function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else if (key in node && typeof value !== "string") node[key] = value;
    else if (value != null) node.setAttribute(key, value);
  }
  node.append(...children.filter((child) => child != null));
  return node;
}

let snapshot = null;
let sectionId = null;
/** Updates the controls on the page from the snapshot, by feature id. */
let updaters = new Map();
/** Stereo features whose channels are shown separately. */
const unlinked = new Set();

// ---------------------------------------------------------------- values

const tidy = (text) => text.replace(/\s+/g, " ").trim();
const clamp = (value, { min, max }) => Math.min(max, Math.max(min, value));

function format(feature, value) {
  const { min, max } = feature.kind;
  value = clamp(value, feature.kind);
  if (feature.scale) {
    const { low, high, unit } = feature.scale;
    const shown = low + ((value - min) / (max - min)) * (high - low);
    // As many decimals as one step needs.
    const stepSize = Math.abs(high - low) / (max - min);
    const digits = stepSize >= 1 ? 0 : Math.min(3, Math.ceil(-Math.log10(stepSize) - 1e-9));
    const sign = unit === "dB" && shown > 0 ? "+" : "";
    return `${sign}${shown.toFixed(digits)}${unit ? ` ${unit}` : ""}`;
  }
  switch (feature.unit) {
    case "percent": return `${value} %`;
    case "tenhertz": return `${value * 10} Hz`;
    case "degrees": return `${value}°`;
    default: return String(value);
  }
}

function features() {
  return snapshot.sections.flatMap((s) => s.groups).flatMap((g) => g.features);
}
const feature = (id) => features().find((f) => f.id === id);

// ------------------------------------------------------------ talking to Rust

function showError(error) {
  $("error").textContent = error ? String(error) : "";
  $("error").hidden = !error;
}

/** Newest unsent value per feature: a dragged slider sends only the latest. */
const pending = new Map();
let sending = false;

function send(id, values) {
  pending.set(id, () => invoke("set_feature", { id, values }));
  flush();
}

async function flush() {
  if (sending) return;
  sending = true;
  try {
    while (pending.size) {
      const [id, call] = pending.entries().next().value;
      pending.delete(id);
      try {
        const result = await call();
        showError(null);
        if (!pending.size) accept(result);
      } catch (error) {
        console.error(id, error);
        showError(String(error));
        // Show what the card really has, not what was asked for.
        if (snapshot) accept(snapshot);
      }
    }
  } catch (error) {
    // A fault in drawing the page must not block every later change.
    console.error(error);
    showError(String(error));
  } finally {
    sending = false;
  }
}

/** The page's structure; when it changes, updating in place is not enough. */
const shape = (s) =>
  JSON.stringify([s.card.id, s.sections.map((x) => x.groups.map((g) => g.features.map((f) => f.id))),
    s.equalizer?.presets, s.equalizer?.own, s.profiles?.names, s.headphones?.items]);

function accept(next) {
  const rebuild = !snapshot || shape(snapshot) !== shape(next);
  snapshot = next;
  if (rebuild) render();
  else for (const update of updaters.values()) update();
}

// ---------------------------------------------------------------- controls

function toggle(f, label) {
  const input = el("input", {
    type: "checkbox",
    class: "switch",
    role: "switch",
    "aria-label": label,
    disabled: !f.writable,
    onchange: () => send(f.id, [input.checked ? 1 : 0]),
  });
  updaters.set(f.id, () => {
    input.checked = feature(f.id).values.some((value) => value !== 0);
  });
  return input;
}

function slider(f, channel, label) {
  const { min, max, step } = f.kind;
  const input = el("input", {
    type: "range", min: `${min}`, max: `${max}`, step: `${step}`,
    "aria-label": label,
    disabled: !f.writable,
    oninput: async () => {
      const target = input.valueAsNumber;
      const current = feature(f.id).values[channel ?? 0];
      // Dragging moves in small steps; a big jump up (a click on the track)
      // asks first where that can be loud.
      if (f.confirm_increase && target - current > (max - min) / 10) {
        update();
        const ok = await confirm(
          `Raise the ${f.label.toLowerCase()} to ${format(f, target)}?`,
          "This can be much louder. Take your headphones off or turn the volume down first.",
          "Raise",
        );
        if (!ok) return;
      }
      const values = [...feature(f.id).values];
      if (channel == null) values.fill(target);
      else values[channel] = target;
      feature(f.id).values = values;
      for (const update of updaters.values()) update();
      send(f.id, values);
    },
  });
  const update = () => {
    const value = feature(f.id).values[channel ?? 0];
    input.valueAsNumber = clamp(value, f.kind);
    input.setAttribute("aria-valuetext", format(f, value));
  };
  return { input, update };
}

function rangeRow(f, label) {
  const value = el("output");
  const stereo = f.values.length === 2;
  const split = stereo && (unlinked.has(f.id) || f.values[0] !== f.values[1]);
  const sliders = split
    ? ["Left", "Right"].map((side, channel) => slider(f, channel, `${label} ${side}`))
    : [slider(f, null, label)];

  updaters.set(f.id, () => {
    const now = feature(f.id).values;
    // Another program changed the balance: show both channels.
    if (stereo && !split && now[0] !== now[1]) return render();
    sliders.forEach((s) => s.update());
    value.textContent = (split ? now : [now[0]]).map((v) => format(f, v)).join(" / ");
  });

  const link = stereo && f.writable
    ? el("button", {
        class: "link",
        onclick: () => {
          if (split) {
            unlinked.delete(f.id);
            const [left, right] = feature(f.id).values;
            // The quieter side wins, so linking never gets louder.
            const level = Math.min(left, right);
            feature(f.id).values = [level, level];
            if (left !== right) send(f.id, [level, level]);
          } else {
            unlinked.add(f.id);
          }
          render();
        },
      }, split ? "Link left and right" : "Set left and right separately")
    : null;

  return el("div", { class: "row" },
    el("div", { class: "head" }, el("span", {}, label), value),
    ...sliders.map((s, i) =>
      split ? el("div", { class: "channel" }, el("span", {}, "LR"[i]), s.input) : s.input),
    link);
}

async function choose(f, index) {
  const { items } = f.kind;
  if (f.confirm_increase && index > feature(f.id).values[0]) {
    const ok = await confirm(
      `Raise the ${f.label.toLowerCase()} to ${tidy(items[index])}?`,
      "This can be much louder. Take your headphones off or turn the volume down first.",
      "Raise",
    );
    if (!ok) return updaters.get(f.id)?.();
  }
  send(f.id, [index]);
}

function choice(f, label) {
  const items = f.kind.items.map(tidy);
  if (items.length <= 5) {
    const buttons = items.map((item, index) =>
      el("button", { disabled: !f.writable, onclick: () => choose(f, index) }, item));
    updaters.set(f.id, () =>
      buttons.forEach((button, index) =>
        button.setAttribute("aria-pressed", String(index === feature(f.id).values[0]))));
    return el("div", { class: "choices", role: "group", "aria-label": label }, ...buttons);
  }
  const select = el("select", {
    "aria-label": label,
    disabled: !f.writable,
    onchange: () => choose(f, select.selectedIndex),
  }, ...items.map((item) => el("option", {}, item)));
  updaters.set(f.id, () => { select.selectedIndex = feature(f.id).values[0]; });
  return select;
}

function row(f) {
  if (f.kind.type === "range") return rangeRow(f, f.label);
  if (f.kind.type === "toggle") {
    if (f.writable) return el("div", { class: "row inline" }, el("span", {}, f.label), toggle(f, f.label));
    const state = el("span", { class: "state" });
    updaters.set(f.id, () => { state.textContent = feature(f.id).values[0] ? "Connected" : "Not connected"; });
    return el("div", { class: "row inline" }, el("span", {}, f.label), state);
  }
  return el("div", { class: "row" },
    el("div", { class: "head" }, el("span", {}, f.label)), choice(f, f.label));
}

/** A feature's row, greyed out and locked while it does nothing, such as a
 *  speaker's level in a speaker setup without that speaker. */
function applyingRow(f) {
  const node = row(f);
  updaters.set(`applies:${f.id}`, () => {
    const applies = feature(f.id)?.applies ?? true;
    node.classList.toggle("inapplicable", !applies);
    node.inert = !applies;
    node.title = applies ? "" : "Does nothing with the current settings.";
  });
  return node;
}

// ------------------------------------------------------------------ pages

function group(g) {
  // A group's "On" toggle belongs next to its title.
  const main = g.features.find((f) => f.kind.type === "toggle" && f.label === "On");
  const needs = g.requires && feature(g.requires)
    ? el("p", { class: "needs" }, `Has no effect while “${groupOf(g.requires).label}” is off.`)
    : null;
  // A group that only applies with one item of a choice, such as an output.
  const [choiceId, item] = g.applies_with ?? [];
  const with_ = choiceId != null && feature(choiceId)?.kind.items?.[item] != null
    ? el("p", { class: "needs" },
        `Only applies while “${feature(choiceId).label}” is “${tidy(feature(choiceId).kind.items[item])}”.`)
    : null;
  const node = el("section", { class: "group" },
    el("header", {}, el("h2", {}, g.label), main ? toggle(main, g.label) : null),
    g.help ? el("p", { class: "help" }, g.help) : null,
    needs,
    with_,
    el("div", { class: "body" },
      g.presets ? groupPresets(g) : null,
      ...g.features.filter((f) => f !== main).map(applyingRow)));
  updaters.set(`group:${g.id}`, () => {
    const blocked = needs != null && !feature(g.requires).values[0];
    if (needs) needs.hidden = !blocked;
    const elsewhere = with_ != null && feature(choiceId).values[0] !== item;
    if (with_) with_.hidden = !elsewhere;
    node.classList.toggle("idle",
      blocked || elsewhere || (main != null && !feature(main.id).values[0]));
  });
  return node;
}

/** Ready-made settings of a group, such as the crossover for a speaker type. */
function groupPresets(g) {
  const { label, names } = g.presets;
  const buttons = names.map((name) => el("button", {
    onclick: () => {
      pending.set(`group-preset:${g.id}`, () => invoke("apply_group_preset", { group: g.id, name }));
      flush();
    },
  }, name));
  updaters.set(`group-presets:${g.id}`, () => {
    const now = snapshot.sections.flatMap((s) => s.groups).find((x) => x.id === g.id);
    buttons.forEach((button, index) =>
      button.setAttribute("aria-pressed", String(names[index] === now?.presets?.active)));
  });
  return el("div", { class: "row" },
    el("div", { class: "head" }, el("span", {}, label)),
    el("div", { class: "choices", role: "group", "aria-label": label }, ...buttons));
}

const groupOf = (id) =>
  snapshot.sections.flatMap((s) => s.groups).find((g) => g.features.some((f) => f.id === id));

function equalizer(g) {
  const { bands, presets, own } = snapshot.equalizer;
  const call = (command, name) => {
    pending.set("equalizer-preset", () => invoke(command, { name }));
    flush();
  };
  const apply = (name) => call("apply_equalizer_preset", name);
  let chooser;
  if (presets.length > 12) {
    // Long lists (such as Sound Blaster Command's) fit better in a menu.
    const option = (name) => el("option", { value: name }, name);
    const builtIn = presets.filter((name) => !own.includes(name));
    const select = el("select", { "aria-label": "Presets", onchange: () => apply(select.value) },
      el("option", { value: "", disabled: true }, "Custom"),
      ...(own.length
        ? [el("optgroup", { label: "Your presets" }, ...own.map(option)),
           el("optgroup", { label: "Built-in" }, ...builtIn.map(option))]
        : presets.map(option)));
    updaters.set("equalizer-presets", () => {
      select.value = snapshot.equalizer.active ?? "";
    });
    chooser = select;
  } else {
    const buttons = presets.map((name) => el("button", { onclick: () => apply(name) }, name));
    updaters.set("equalizer-presets", () =>
      buttons.forEach((button, index) =>
        button.setAttribute("aria-pressed", String(presets[index] === snapshot.equalizer.active))));
    chooser = el("div", { class: "choices presets", role: "group", "aria-label": "Presets" }, ...buttons);
  }

  const save = async () => {
    const active = snapshot.equalizer.active;
    const name = await askName("Save as a preset", "Saves the bands as they are now.",
      own.includes(active) ? active : "");
    if (!name) return;
    if (own.includes(name) && name !== active && !await confirm(
      `Replace “${name}”?`, "Your preset of that name gets the bands as they are now.", "Replace")) return;
    call("save_equalizer_preset", name);
  };
  const remove = el("button", {
    class: "link",
    onclick: async () => {
      const name = snapshot.equalizer.active;
      if (await confirm(`Delete “${name}”?`, "The bands stay as they are.", "Delete")) {
        call("delete_equalizer_preset", name);
      }
    },
  }, "Delete preset");
  updaters.set("equalizer-delete", () => {
    remove.hidden = !own.includes(snapshot.equalizer.active);
  });
  const actions = el("div", { class: "preset-actions" },
    el("button", { class: "link", onclick: save }, "Save as preset…"), remove);

  const columns = bands.map((id) => {
    const f = feature(id);
    const value = el("output");
    const { input, update } = slider(f, null, `${f.label} Hz`);
    updaters.set(id, () => {
      update();
      value.textContent = format(f, feature(id).values[0]).replace(" dB", "");
    });
    return el("div", { class: "band" }, value,
      el("div", { class: "fader" }, input), el("span", {}, f.label));
  });

  return el("section", { class: "group wide" },
    el("header", {}, el("h2", {}, "Presets")),
    chooser,
    actions,
    el("div", { class: "bands" }, ...columns),
    el("p", { class: "help" }, "Gain in dB per frequency in Hz."));
}

// ---------------------------------------------------------------- profiles

/** Runs a change after the ones still on their way; it returns the new state. */
function queue(key, call) {
  pending.set(key, call);
  flush();
}

function notice(text) {
  $("notice").textContent = text;
  $("notice").hidden = !text;
}

function useProfile(name) {
  queue("profile", async () => {
    notice("");
    let { snapshot: next, applied } = await invoke("apply_profile", { name, raise: false });
    if (applied.held_back.length) {
      accept(next);
      const ok = await confirm(
        `Also raise ${applied.held_back.join(", ")}?`,
        `“${name}” has these louder than they are now. Take your headphones off or turn the volume down first.`,
        "Raise",
      );
      if (ok) ({ snapshot: next, applied } = await invoke("apply_profile", { name, raise: true }));
    }
    if (applied.failed.length) notice(`The card did not take: ${applied.failed.join(", ")}.`);
    return next;
  });
}

async function saveProfile(suggested) {
  const name = await askName("Save as a profile",
    "Saves every setting except the output, the volume and the headphone gain.", suggested ?? "");
  if (!name) return;
  if (snapshot.profiles.names.includes(name) && name !== suggested && !await confirm(
    `Replace “${name}”?`, "The profile of that name gets the settings as they are now.", "Replace")) return;
  queue("profile", () => invoke("save_profile", { name }));
}

async function renameProfile(name) {
  const newName = await askName(`Rename “${name}”`, "", name, "Rename");
  if (newName && newName !== name) queue("profile", () => invoke("rename_profile", { name, newName }));
}

async function exportProfile(name) {
  try {
    notice(`Profile exported: ${await invoke("export_profile", { name })}`);
  } catch (error) {
    showError(`Could not export the profile: ${error}`);
  }
}

async function importProfile(file) {
  // Profiles are a few kB; anything big is not one.
  if (file.size > 1_000_000) return showError(`Cannot import: “${file.name}” is not a profile.`);
  const text = await file.text();
  queue("profile", async () => {
    const { snapshot: next, name } = await invoke("import_profile", { text });
    notice(`Profile imported: ${name}`);
    return next;
  });
}

async function deleteProfile(name) {
  if (await confirm(`Delete “${name}”?`, "The card keeps its settings as they are.", "Delete")) {
    queue("profile", () => invoke("delete_profile", { name }));
  }
}

function outputsGroup() {
  const { names, outputs } = snapshot.profiles;
  if (!outputs.length) return null;
  const rows = outputs.map(({ output }) => {
    const select = el("select", {
      "aria-label": output,
      onchange: () => queue("profile", () =>
        invoke("set_output_profile", { output, profile: select.value || null })),
    }, el("option", { value: "" }, "None"), ...names.map((name) => el("option", { value: name }, name)));
    updaters.set(`output:${output}`, () => {
      select.value = snapshot.profiles.outputs.find((o) => o.output === output)?.profile ?? "";
    });
    return el("div", { class: "row" }, el("div", { class: "head" }, el("span", {}, output)), select);
  });
  return el("section", { class: "group wide" },
    el("header", {}, el("h2", {}, "Per output")),
    el("p", { class: "help" },
      "When the card switches to an output, it uses this profile. " +
      "Sound Blaster Command, while it runs, also loads its own settings on a switch."),
    ...rows);
}

function profilesPage() {
  const { names } = snapshot.profiles;
  const picker = el("input", {
    type: "file", accept: ".json,application/json", hidden: true,
    onchange: () => {
      const [file] = picker.files;
      picker.value = "";
      if (file) importProfile(file);
    },
  });
  const rows = names.map((name) => {
    const state = el("span", { class: "state" });
    const use = el("button", { onclick: () => useProfile(name) }, "Use");
    updaters.set(`profile:${name}`, () => {
      const active = snapshot.profiles.active === name;
      state.textContent = active ? "In use" : "";
      use.setAttribute("aria-pressed", String(active));
    });
    return el("li", { class: "profile" },
      el("span", { class: "name" }, name), state,
      el("div", { class: "choices" }, use,
        el("button", { onclick: () => renameProfile(name) }, "Rename"),
        el("button", { onclick: () => exportProfile(name) }, "Export"),
        el("button", { onclick: () => deleteProfile(name) }, "Delete")));
  });
  return el("div", { class: "groups" }, el("section", { class: "group wide" },
    el("header", {}, el("h2", {}, "Your profiles")),
    el("p", { class: "help" },
      "A profile keeps every setting except the output, the volume and the headphone gain. " +
      "Where raising a setting asks first, using a profile asks too."),
    names.length
      ? el("ul", { class: "profiles" }, ...rows)
      : el("p", { class: "empty" }, "No profiles yet."),
    el("div", { class: "preset-actions" },
      el("button", {
        class: "link",
        onclick: () => saveProfile(names.includes(snapshot.profiles.active) ? snapshot.profiles.active : null),
      }, "Save current settings as a profile…"),
      el("button", { class: "link", onclick: () => picker.click() }, "Import a profile…"),
      picker)),
    outputsGroup());
}

// -------------------------------------------------------------- headphones

/** The gain the card's limits give an impedance, or null. */
function headphoneGain(impedance) {
  const { gains, gain_limits: limits } = snapshot.headphones;
  if (!gains.length || !(impedance > 0)) return null;
  return gains[limits.filter((limit) => impedance >= limit).length] ?? null;
}

/** The loudest peak allowed unless the user chooses another, in dB SPL. */
const DEFAULT_LIMIT = 100;

/** The loudest peak at full volume per gain, as text (e.g. "103 dB SPL on
 *  Low, 107 on Normal"), or null without what it needs. */
function peaksAtFullVolume(sensitivity, unit, ohms) {
  const { volts, gains } = snapshot.headphones;
  if (!(sensitivity > 0) || !volts.length) return null;
  const atOneVolt = unit === "db_per_v" ? sensitivity
    : ohms > 0 ? sensitivity + 10 * Math.log10(1000 / ohms) : null;
  if (atOneVolt === null) return null;
  const peaks = volts.map((v) => Math.round(atOneVolt + 20 * Math.log10(v)));
  if (!gains.length || gains.length !== volts.length) return `${Math.max(...peaks)} dB SPL`;
  const short = (gain) => gain.replace(/\s*\(.*\)$/, "");
  return peaks.map((peak, i) => `${peak}${i ? "" : " dB SPL"} on ${short(gains[i])}`).join(", ");
}

/** What the volume limit of the headphone in use does now. */
function limitText() {
  const limit = snapshot.headphones?.limit;
  if (!limit) return "";
  const db = (value) => value.toFixed(1).replace("-", "−");
  return limit.cap < 0
    ? `Volume limit: full volume would reach ${limit.peak} dB SPL, so the volume stays at ` +
      `${db(limit.cap)} dB or lower for peaks of ${limit.limit} dB.`
    : `Volume limit: full volume reaches ${limit.peak} dB SPL, within the limit of ${limit.limit} dB.`;
}

function useHeadphone(name) {
  queue("headphone", async () => {
    let { snapshot: next, raise } = await invoke("use_headphone", { name, raise: false });
    if (raise) {
      accept(next);
      const ok = await confirm(
        `Raise the headphone gain to ${tidy(raise)}?`,
        `“${name}” needs it for its impedance. Take your headphones off or turn the volume down first.`,
        "Raise",
      );
      if (ok) ({ snapshot: next } = await invoke("use_headphone", { name, raise: true }));
    }
    return next;
  });
}

/** Opens the editor for headphone `original` (null: a new one), filled with
 *  `filled` if given, such as a curve from AutoEQ. */
function editHeadphone(original, filled = null) {
  const { items, bands: labels } = snapshot.headphones;
  const saved = items.find((h) => h.name === original);
  // A curve from AutoEQ brings no impedance, sensitivity or limit: those of
  // the headphone it replaces stay.
  const item = filled
    ? {
      ...filled,
      impedance: filled.impedance ?? saved?.impedance ?? null,
      sensitivity: filled.sensitivity ?? saved?.sensitivity ?? null,
      unit: filled.sensitivity != null ? filled.unit : saved?.unit ?? "db_per_mw",
      limit: saved?.limit ?? filled.limit,
    }
    : saved ?? {
      name: "", impedance: null, preamp: 0, bands: labels.map(() => 0),
      sensitivity: null, unit: "db_per_mw", limit: DEFAULT_LIMIT,
    };
  const number = (label, value) => {
    const input = el("input", {
      type: "number", min: "-12", max: "12", step: "0.1", value: String(value),
      "aria-label": `${label} in dB`,
    });
    return { row: el("label", {}, el("span", {}, label), input), input };
  };
  const preamp = number("Preamp", item.preamp);
  const bands = labels.map((label, index) => number(label, item.bands[index] ?? 0));
  $("headphone-bands").replaceChildren(preamp.row, ...bands.map((band) => band.row));
  $("headphone-title").textContent = original ? `Edit “${original}”` : "Add a headphone";
  $("headphone-name").value = item.name;
  const impedance = $("headphone-impedance");
  impedance.value = item.impedance ?? "";
  const gainText = () => {
    const gain = headphoneGain(Number(impedance.value));
    $("headphone-gain").textContent = gain
      ? `Gain for this impedance: ${tidy(gain)}.`
      : "Without an impedance the gain stays as it is.";
  };
  const sensitivity = $("headphone-sensitivity");
  const unit = $("headphone-unit");
  const limit = $("headphone-limit");
  sensitivity.value = item.sensitivity ?? "";
  unit.value = item.unit ?? "db_per_mw";
  limit.value = item.limit ?? DEFAULT_LIMIT;
  $("headphone-limit-fields").hidden = !snapshot.headphones.volts.length;
  const limitHelp = () => {
    const peaks = peaksAtFullVolume(Number(sensitivity.value), unit.value, Number(impedance.value));
    $("headphone-limit-text").textContent = !(Number(sensitivity.value) > 0)
      ? "Without a sensitivity there is no limit. Find it in the headphone's specifications."
      : !peaks
        ? "dB/mW needs the impedance above."
        : `At full volume the loudest peak would be ${peaks}. While this headphone is in use, the ` +
          `app keeps the volume low enough for ${Number(limit.value) || DEFAULT_LIMIT} dB, also when ` +
          "the volume is raised elsewhere.";
  };
  impedance.oninput = () => { gainText(); limitHelp(); };
  sensitivity.oninput = limitHelp;
  unit.onchange = limitHelp;
  limit.oninput = limitHelp;
  gainText();
  limitHelp();

  const dialog = $("headphone");
  dialog.returnValue = "cancel";
  dialog.showModal();
  dialog.addEventListener("close", () => {
    const name = $("headphone-name").value.trim();
    if (dialog.returnValue !== "ok" || !name) return;
    const ohms = Number(impedance.value);
    const headphone = {
      name,
      impedance: ohms > 0 ? ohms : null,
      preamp: Number(preamp.input.value) || 0,
      bands: bands.map((band) => Number(band.input.value) || 0),
      sensitivity: Number(sensitivity.value) > 0 ? Number(sensitivity.value) : null,
      unit: unit.value,
      limit: Number(limit.value) || DEFAULT_LIMIT,
    };
    queue("headphone", () => invoke("save_headphone", { original: original ?? null, headphone }));
  }, { once: true });
}

/** A curve to review: a headphone of the same name gets it in place of its own. */
function reviewCurve(headphone) {
  const same = snapshot.headphones.items.some((h) => h.name === headphone.name);
  editHeadphone(same ? headphone.name : null, headphone);
}

/** The search field for AutoEQ's measurements, with its results below. */
function autoeqSearch() {
  const status = el("p", { class: "help" },
    "Finds a headphone among AutoEQ's measurements (needs an internet connection the first time).");
  const results = el("ul", { class: "results" });
  let timer = null;
  let asked = 0;
  const input = el("input", {
    type: "search", placeholder: "Search AutoEQ, e.g. HD 600", "aria-label": "Search AutoEQ",
    oninput: () => {
      clearTimeout(timer);
      timer = setTimeout(async () => {
        const query = input.value.trim();
        const mine = ++asked;
        if (query.length < 2) return results.replaceChildren();
        try {
          if (!results.children.length) status.textContent = "Searching…";
          const found = await invoke("search_autoeq", { query });
          if (mine !== asked) return;
          status.textContent = found.length
            ? "Choose a measurement to review its curve."
            : "Nothing found. Try fewer or other words.";
          results.replaceChildren(...found.map((entry) => el("li", {},
            el("button", { class: "result", onclick: () => pick(entry) },
              el("span", { class: "name" }, entry.name),
              el("span", { class: "state" }, entry.source ? `by ${entry.source}` : "")))));
        } catch (error) {
          if (mine === asked) status.textContent = String(error);
        }
      }, 250);
    },
  });
  const pick = async (entry) => {
    try {
      status.textContent = `Fetching the curve of ${entry.name}…`;
      reviewCurve(await invoke("fetch_autoeq", { path: entry.path }));
      status.textContent = `Curve by ${entry.source || "AutoEQ"}. AutoEQ has no impedance: add it from the headphone's specifications.`;
    } catch (error) {
      status.textContent = `Could not fetch the curve: ${error}`;
    }
  };
  return el("div", { class: "autoeq" }, input, status, results);
}

async function importCurve(file) {
  // A 10-band file is a few hundred bytes.
  if (file.size > 100_000) return showError(`Cannot import: “${file.name}” is not an AutoEQ 10-band file.`);
  const name = file.name.replace(/\.txt$/i, "").replace(/\s*FixedBandEQ$/i, "");
  try {
    reviewCurve(await invoke("read_autoeq_file", { name, text: await file.text() }));
  } catch (error) {
    showError(String(error));
  }
}

async function deleteHeadphone(name) {
  if (await confirm(`Delete “${name}”?`, "Its correction leaves the equalizer.", "Delete")) {
    queue("headphone", () => invoke("delete_headphone", { name }));
  }
}

function headphonesPage() {
  const { items, output } = snapshot.headphones;
  const picker = el("input", {
    type: "file", accept: ".txt,text/plain", hidden: true,
    onchange: () => {
      const [file] = picker.files;
      picker.value = "";
      if (file) importCurve(file);
    },
  });
  const select = el("select", {
    "aria-label": "Headphone in use",
    onchange: () => useHeadphone(select.value || null),
  }, el("option", { value: "" }, "None"), ...items.map((h) => el("option", { value: h.name }, h.name)));
  const limit = el("p", { class: "help" });
  updaters.set("headphone-in-use", () => {
    select.value = snapshot.headphones.in_use ?? "";
    limit.textContent = limitText();
    limit.hidden = !limit.textContent;
  });
  const rows = items.map((h) => {
    const gain = headphoneGain(h.impedance);
    const unit = h.unit === "db_per_v" ? "dB/V" : "dB/mW";
    const details = [
      h.impedance ? `${h.impedance} Ω` : null,
      gain ? `gain ${tidy(gain)}` : null,
      h.sensitivity && snapshot.headphones.volts.length ? `${h.sensitivity} ${unit}, peaks up to ${h.limit} dB` : null,
    ].filter(Boolean).join(", ");
    return el("li", { class: "profile" },
      el("span", { class: "name" }, h.name), el("span", { class: "state" }, details),
      el("div", { class: "choices" },
        el("button", { onclick: () => editHeadphone(h.name) }, "Edit"),
        el("button", { onclick: () => deleteHeadphone(h.name) }, "Delete")));
  });
  return el("div", { class: "groups" },
    el("section", { class: "group wide" },
      el("header", {}, el("h2", {}, "In use")),
      el("p", { class: "help" },
        `While the output is “${output}”, the equalizer plays this headphone's correction on top of ` +
        "your settings. The equalizer page keeps showing your settings. Putting one in use also sets " +
        "the gain its impedance needs, while the headphones play."),
      el("div", { class: "row" }, el("div", { class: "head" }, el("span", {}, "Headphone")), select),
      limit),
    el("section", { class: "group wide" },
      el("header", {}, el("h2", {}, "Your headphones")),
      el("p", { class: "help" }, "A correction curve per headphone, in dB per band, and its impedance."),
      items.length
        ? el("ul", { class: "profiles" }, ...rows)
        : el("p", { class: "empty" }, "No headphones yet."),
      el("div", { class: "preset-actions" },
        el("button", { class: "link", onclick: () => editHeadphone(null) }, "Add a headphone…"),
        el("button", { class: "link", onclick: () => picker.click() }, "Import an AutoEQ 10-band file…"),
        picker)),
    el("section", { class: "group wide" },
      el("header", {}, el("h2", {}, "From AutoEQ")),
      autoeqSearch()));
}

function render() {
  updaters = new Map();
  // The user's headphones and profiles are pages of their own, after the
  // card's sections.
  const pages = [
    ...snapshot.sections,
    ...(snapshot.headphones ? [{ id: "own-headphones", label: "Your headphones", groups: [] }] : []),
    ...(snapshot.profiles ? [{ id: "profiles", label: "Profiles", groups: [] }] : []),
  ];
  const section = pages.find((s) => s.id === sectionId) ?? pages[0];
  sectionId = section?.id;
  $("sections").replaceChildren(...pages.map((s) =>
    el("button", {
      "aria-current": s === section ? "page" : null,
      onclick: () => { sectionId = s.id; render(); $("sections").querySelector("[aria-current]").focus(); },
    }, s.label)));
  $("title").textContent = section?.label ?? "";
  const isBands = (g) => snapshot.equalizer && g.features.some((f) => f.id === snapshot.equalizer.bands[0]);
  const page = { profiles: profilesPage, "own-headphones": headphonesPage }[section?.id];
  $("content").replaceChildren(page ? page() : el("div", { class: "groups" },
    ...(section?.groups ?? []).map((g) => (isBands(g) ? equalizer(g) : group(g)))));
  for (const update of [...updaters.values()]) update();
}

function confirm(title, text, ok) {
  const dialog = $("confirm");
  $("confirm-title").textContent = title;
  $("confirm-text").textContent = text;
  $("confirm-ok").textContent = ok;
  dialog.returnValue = "cancel";
  dialog.showModal();
  return new Promise((resolve) =>
    dialog.addEventListener("close", () => resolve(dialog.returnValue === "ok"), { once: true }));
}

/** Asks for a name; resolves to the trimmed name, or null when cancelled. */
function askName(title, text, value, ok = "Save") {
  const dialog = $("name");
  const input = $("name-input");
  $("name-title").textContent = title;
  $("name-text").textContent = text;
  $("name-ok").textContent = ok;
  input.value = value;
  dialog.returnValue = "cancel";
  dialog.showModal();
  input.select();
  return new Promise((resolve) =>
    dialog.addEventListener("close", () =>
      resolve(dialog.returnValue === "ok" && input.value.trim() ? input.value.trim() : null), { once: true }));
}

function showEmpty(title, text) {
  snapshot = null;
  updaters = new Map();
  $("sections").replaceChildren();
  $("title").textContent = title;
  $("content").replaceChildren(
    el("p", { class: "empty" }, text),
    el("div", { class: "row choices" }, el("button", { onclick: start }, "Look again")));
}

async function open(id) {
  try {
    showError(null);
    pending.clear();
    snapshot = null;
    accept(await invoke("open_card", { id }));
  } catch (error) {
    showEmpty("Card not available", String(error));
  }
}

async function start() {
  try {
    const cards = await invoke("list_cards");
    $("cards").replaceChildren(...cards.map((card) => el("option", { value: card.id }, card.name)));
    $("cards").disabled = !cards.length;
    if (cards.length) await open(cards[0].id);
    else showEmpty("No sound card found", navigator.userAgent.includes("Windows")
      ? "On Windows the app needs Creative's driver for the card. Use “Save report” to see what the driver offers."
      : "Check that the card is installed and that its driver is loaded.");
  } catch (error) {
    showEmpty("Could not list the sound cards", String(error));
  }
}

async function saveReport() {
  try {
    const path = await invoke("save_report");
    $("notice").textContent = `Report saved: ${path}`;
    $("notice").hidden = false;
  } catch (error) {
    showError(`Could not save the report: ${error}`);
  }
}

$("report").addEventListener("click", saveReport);
$("cards").addEventListener("change", () => open($("cards").value));
listen("changed", ({ payload }) => {
  // Ignore news while the user's own changes are still on their way.
  if (snapshot && !sending && payload.card.id === snapshot.card.id) accept(payload);
});
/** Questions raised by the card's own changes, one dialog at a time. */
let asking = Promise.resolve();
const askInTurn = (question) => { asking = asking.then(question).catch(showError); };

listen("profile-applied", ({ payload: { name, applied } }) => {
  notice(`Output switched: now using “${name}”.` +
    (applied.failed.length ? ` The card did not take: ${applied.failed.join(", ")}.` : ""));
  if (!applied.held_back.length) return;
  askInTurn(async () => {
    const ok = await confirm(
      `Also raise ${applied.held_back.join(", ")}?`,
      `“${name}” has these louder than they are now. Take your headphones off or turn the volume down first.`,
      "Raise",
    );
    if (ok) queue("profile", async () => (await invoke("apply_profile", { name, raise: true })).snapshot);
  });
});
listen("headphone-gain", ({ payload: { name, gain } }) => askInTurn(async () => {
  const ok = await confirm(
    `Raise the headphone gain to ${tidy(gain)}?`,
    `“${name}” is in use and needs it for its impedance. Take your headphones off or turn the volume down first.`,
    "Raise",
  );
  if (ok) queue("headphone", async () => (await invoke("use_headphone", { name, raise: true })).snapshot);
}));
listen("volume-limited", ({ payload: { headphone, limit } }) =>
  notice(`Volume turned down: “${headphone}” is limited to peaks of ${limit} dB SPL.`));
listen("profile-failed", ({ payload }) => showError(`Could not switch the profile: ${payload}`));
listen("card-lost", ({ payload }) => showEmpty("The sound card is gone", payload));
start();
