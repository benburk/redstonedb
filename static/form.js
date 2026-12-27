// Details forms. Without this script every field shows and the server
// checks them all; with it, fields follow the chosen category.

// `text`'s letters and digits alone, in lowercase, so `Carry-Save Adder`
// and `carry save adder` read alike, as the server's `squashed` does.
const squashed = (text) => text.toLowerCase().replace(/[^a-z0-9]/g, "");

// The option among a category menu's `options` that `text` names, by its
// label or its name whatever the capitals, spacing, and punctuation, as the
// server's `Category::find` reads it; none for a category off the list.
const namedCategory = (options, text) => {
  const typed = squashed(text);
  if (typed === "") return undefined;
  return options.find(
    (option) =>
      squashed(option.dataset.value) === typed ||
      squashed(option.dataset.name) === typed,
  );
};

// Whether `option` is one `text` may be after: its label, or one of its
// other search words, holds what is typed, punctuation aside.
const offers = (option, text) => {
  const typed = squashed(text);
  const words = [option.dataset.value, ...option.dataset.aliases.split("|")];
  return words.some((word) => squashed(word).includes(typed));
};

// Category fields: the category is typed, with a menu of the standard ones
// under their sections, and the fields follow the one it names, by label or
// name in any capitals. A standard category, one probing recognizes, has
// every measured detail worked out from its file and by the simulation: its
// width, orientation, and stacking show what was found, locked. Any other name puts the build off the list, described by
// hand; that waits until the box is left, so the fields do not jump while a
// name is typed.
for (const input of document.querySelectorAll("input[data-category]")) {
  const form = input.closest("form");
  const menu = document.getElementById(input.getAttribute("aria-controls"));
  const options = [...menu.querySelectorAll('[role="option"]')];
  const groups = [...menu.querySelectorAll("[data-group]")];
  const noMatch = menu.querySelector("[data-no-match]");

  const chosen = () => namedCategory(options, input.value);

  const update = (settled) => {
    const option = chosen();
    if (!option && !settled) return;
    const has = (attribute) => option?.hasAttribute(attribute) ?? false;
    const listed = has("data-listed");
    // One not recognized as its listed category goes up unverified, its
    // specs typed, its width among them.
    const unverified = listed && form.hasAttribute("data-unverified");
    const evaluated = listed && !unverified;
    for (const what of ["width", "orientation", "stacking"]) {
      const derived = form.querySelector(`[data-derived-${what}]`);
      const typed = form.querySelector(`[data-typed-${what}]`);
      if (derived) derived.hidden = !evaluated;
      if (typed) typed.hidden = what === "width" ? !unverified : evaluated;
    }
    // A category such as ALU is never stacked, so neither is asked.
    if (has("data-never-stacks")) {
      for (const field of form.querySelectorAll("[data-typed-stacking], [data-derived-stacking]")) {
        field.hidden = true;
      }
    }
    form.querySelector("[data-usual-logic]").textContent =
      `As the category usually is (${option?.dataset.logic ?? "unknown"})`;
    const logic = form.querySelector("[data-logic-field]");
    if (logic) logic.hidden = evaluated;
    // Other asks for the build's own name; a listed category names it.
    const name = form.querySelector("[data-other-name]");
    if (name) {
      const other = option?.dataset.name === "other";
      name.hidden = !other;
      name.querySelector("input").required = other;
    }
  };
  // The checks say whether it goes up unverified once they have run.
  form.addEventListener("filing", () => update(true));

  // The menu: the categories whose labels hold the typed text, all of them
  // for an empty box or one that already names a category, so its
  // neighbours can be picked instead.
  const visible = () => options.filter((option) => !option.hidden);
  let active = null;
  const highlight = (option) => {
    active?.setAttribute("aria-selected", "false");
    active = option;
    if (option) {
      option.setAttribute("aria-selected", "true");
      input.setAttribute("aria-activedescendant", option.id);
      option.scrollIntoView({ block: "nearest" });
    } else {
      input.removeAttribute("aria-activedescendant");
    }
  };
  const filter = () => {
    const all = squashed(input.value) === "" || chosen() !== undefined;
    for (const option of options) {
      option.hidden = !all && !offers(option, input.value);
    }
    for (const group of groups) {
      group.hidden = !group.querySelector('[role="option"]:not([hidden])');
    }
    noMatch.hidden = visible().length > 0;
    if (active?.hidden) highlight(null);
  };
  const open = () => {
    filter();
    menu.hidden = false;
    input.setAttribute("aria-expanded", "true");
  };
  const close = () => {
    menu.hidden = true;
    input.setAttribute("aria-expanded", "false");
    highlight(null);
  };
  // Picking is a change like typing and leaving the box, so whatever
  // follows the category hears of it.
  const pick = (option) => {
    input.value = option.dataset.value;
    close();
    input.dispatchEvent(new Event("change"));
  };

  input.addEventListener("focus", open);
  input.addEventListener("click", open);
  input.addEventListener("input", () => {
    open();
    highlight(null);
    update(false);
  });
  input.addEventListener("change", () => update(true));
  input.addEventListener("blur", close);
  input.addEventListener("keydown", (event) => {
    const shown = visible();
    const at = shown.indexOf(active);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (menu.hidden) open();
      const step = event.key === "ArrowDown" ? 1 : -1;
      const next = at === -1 ? (step === 1 ? 0 : shown.length - 1) : at + step;
      highlight(shown[Math.max(0, Math.min(shown.length - 1, next))] ?? null);
    } else if (event.key === "Enter" && !menu.hidden && active) {
      // Picks the highlighted category rather than sending the form.
      event.preventDefault();
      pick(active);
    } else if (event.key === "Escape" && !menu.hidden) {
      event.preventDefault();
      close();
    }
  });
  // Pressing, not clicking, so the box keeps its focus and does not close
  // the menu first.
  menu.addEventListener("mousedown", (event) => {
    event.preventDefault();
    const option = event.target.closest('[role="option"]');
    if (option) pick(option);
  });

  update(true);
}

// The synchronized toggle of a build where it is unknown shows as neither
// on nor off, and stays unknown until it is clicked.
for (const toggle of document.querySelectorAll("input[data-unknown]")) {
  const marker = toggle.form.querySelector(
    '[data-timing-fields] input[name="synchronized_unknown"]',
  );
  toggle.indeterminate = true;
  toggle.addEventListener("change", () => marker?.remove(), { once: true });
}

// Pill fields, for tags, authors, and contributors: pick a suggestion, or type a value
// and press Enter or comma, to add it as a pill. A value that is not a
// suggestion is added when it matches the field's pattern. Backspace in
// the empty box removes the last pill. Each pill carries a hidden input,
// so the chosen values are sent with the form.
for (const field of document.querySelectorAll("[data-pill-field]")) {
  const entry = field.querySelector("input[list]");
  const chosen = field.querySelector("[data-chosen]");
  const message = field.querySelector("[data-message]");
  const template = field.querySelector("[data-template]");
  const options = [...field.querySelectorAll("datalist option")];
  const pattern = new RegExp(field.dataset.pattern);
  const name = field.dataset.name;
  // The text box only feeds the pills once this script runs.
  entry.name = "";

  // The suggestion `text` names, by its label or its value.
  const find = (text) => {
    const wanted = text.trim().toLowerCase();
    return options.find(
      (option) =>
        option.value.toLowerCase() === wanted ||
        option.dataset.value === wanted.replaceAll(" ", "_"),
    );
  };

  // Adds the typed value; false when it cannot be added.
  const add = () => {
    message.textContent = "";
    const text = entry.value.trim();
    if (text === "") return true;
    const option = find(text);
    let pill;
    if (option) {
      pill = {
        label: option.value,
        value: option.dataset.value,
        class: option.dataset.class,
      };
    } else if (pattern.test(text)) {
      // Names keep their capitals; tags are lowercase words.
      const label = "keepCase" in field.dataset ? text : text.toLowerCase().replace(/\s+/g, " ");
      pill = {
        label,
        value: label.replaceAll(" ", "_"),
        class: field.dataset.newClass,
      };
    } else {
      message.textContent = field.dataset.hint.replace("{}", text);
      return false;
    }
    const taken = [...chosen.querySelectorAll(`input[name="${name}"]`)];
    if (!taken.some((input) => input.value === pill.value)) {
      const item = template.content.firstElementChild.cloneNode(true);
      item.querySelector("[data-pill]").classList.add(pill.class);
      item.querySelector("[data-label]").textContent = pill.label;
      item.querySelector("[data-remove]").setAttribute("aria-label", `Remove ${pill.label}`);
      item.querySelector(`input[name="${name}"]`).value = pill.value;
      chosen.append(item);
    }
    entry.value = "";
    entry.focus();
    return true;
  };

  entry.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    if (event.key === "Enter" || event.key === ",") {
      event.preventDefault();
      add();
    } else if (event.key === "Backspace" && entry.value === "") {
      chosen.lastElementChild?.remove();
    }
  });
  // Picking a suggestion replaces the text in one step; add it at once.
  entry.addEventListener("input", (event) => {
    if (event.inputType === "insertReplacementText" || !(event instanceof InputEvent)) {
      add();
    }
  });
  chosen.addEventListener("click", (event) => {
    const remove = event.target.closest("[data-remove]");
    if (!remove) return;
    remove.closest("li").remove();
    entry.focus();
  });
  // A value typed but not yet added still goes with the form.
  field.closest("form").addEventListener("submit", (event) => {
    if (!add()) event.preventDefault();
  });
}

// A link to the file chooser opens it, folded away as it starts.
for (const link of document.querySelectorAll("a[data-open-chooser]")) {
  link.addEventListener("click", () => {
    const chooser = document.getElementById("file-chooser");
    if (chooser) chooser.open = true;
  });
}

// Simulation: the category chooses a build's test, so the result under the
// form, a live panel, is redrawn whenever it changes: first
// the cases, then, once they pass, the slower timing, which the cases'
// section loads by itself. The edit page starts with the stored result, so
// it redraws only once one changes. A category with no test answers at
// once, so the waiting note shows only for a run that takes a while. A
// passing result means latency and synchronized are measured, so their
// fields lock and fill in as the timing comes.
//
// The category's badge follows along, saying whether the build is
// verified; and the button waits for the cases' result, though not the
// timing, which carries on after publishing. Anything the server found, such as a
// duplicate, it disables the button for itself and says why beside it,
// which this leaves be.
for (const form of document.querySelectorAll("form[data-simulate]")) {
  const results = () => document.getElementById("simulation-results");
  const category = form.querySelector('input[name="category"]');
  const timingFields = form.querySelector("[data-timing-fields]");
  const marker = form.querySelector("[data-measured-marker]");
  const button = form.querySelector("[data-publish]");
  const reason = form.querySelector("[data-gate-reason]");
  const key = () => category.value.trim().toLowerCase();
  let asked = null;
  // Requests for the cases under way; the button waits on them.
  let running = 0;

  // Waiting is aria-disabled, not disabled, as the button may have focus,
  // which disabling it would drop; a press while it waits is refused here.
  const gate = () => {
    if (button.disabled) return;
    if (running > 0) {
      button.setAttribute("aria-disabled", "true");
      reason.textContent = "Waiting for the simulation…";
    } else {
      button.removeAttribute("aria-disabled");
      reason.textContent = "";
    }
  };
  form.addEventListener("submit", (event) => {
    if (button.getAttribute("aria-disabled") === "true") event.preventDefault();
  });

  // The category's badge: `pass`, `fail` for cases wrong, `warn` for a
  // test that couldn't run, `run` while simulating, or none, which hides
  // it.
  const badge = form.querySelector("[data-verdict-badge]");
  const verdict = (state) => {
    if (!badge) return;
    const [words, kind] = {
      pass: ["Verified", "badge-found"],
      warn: ["Untested", "badge-failing"],
      fail: ["Failing", "badge-failing"],
      run: ["Simulating…", "badge-author"],
    }[state] ?? ["", ""];
    badge.hidden = !words;
    badge.textContent = words;
    badge.className = `badge ${kind}`;
  };
  // What the page first said, from the check by function or the stored
  // result, for when the simulation has nothing to say.
  const first = form.dataset.verdict;

  // A category with a test has its latency and synchronized measured, so
  // their fields lock from the start, and are not sent, unless the
  // simulation could not run the build, as for a block it does not model.
  // `fresh` is false while a new result is on its way. A new version's form
  // has no latency fields to lock.
  const categoryOptions = [...form.querySelectorAll("[data-category-menu] [role=option]")];
  const chosenOption = () => namedCategory(categoryOptions, category.value);
  const measured = (fresh = true) => {
    found(fresh);
    if (!timingFields) return;
    const option = chosenOption();
    const tested = option?.hasAttribute("data-listed") ?? false;
    const shown = fresh ? results() : null;
    const skipped = shown?.querySelector("[data-skipped]") != null;
    const passed = shown?.querySelector("[data-measures-timing]") != null;
    // One that fails goes up off the list, described by hand.
    const ran = shown?.querySelector("#simulation") != null;
    // An unverified build is tested, not measured, so its timing is typed.
    const measures = !form.hasAttribute("data-unverified") && (ran ? passed : tested && !skipped);
    const timing = shown?.querySelector("[data-timing]");
    const latency = timingFields.querySelector('input[name="latency"]');
    const synced = timingFields.querySelector('input[name="synchronized"]');
    for (const input of [latency, synced]) input.disabled = measures;
    marker.disabled = !measures;
    for (const mark of timingFields.querySelectorAll("[data-found-mark]")) {
      mark.hidden = !measures;
      mark.textContent = timing ? " · measured" : " · measuring…";
    }
    if (!measures) return;
    // Filled once measured, blank and neither on nor off until then.
    latency.value = timing?.dataset.latency ?? "";
    synced.indeterminate = !timing;
    synced.checked = timing?.dataset.synced === "true";
  };
  // A recognized build's stacking is the simulation's, which the field shows
  // once it has run.
  const derivedStacking = form.querySelector("[data-derived-stacking]");
  const found = (fresh) => {
    if (!derivedStacking) return;
    const stack = fresh ? results().querySelector("[data-stack]")?.dataset.stack : null;
    derivedStacking.querySelector("[data-stack-note]").textContent =
      stack ?? "Found by the simulation once it has run.";
  };

  // The verdict once a result is in: verified or not as the filing
  // says, else as the cases came out; with no test, what the page first
  // said.
  const settled = () => {
    const filing = results().querySelector("[data-filing]");
    if (filing) {
      form.toggleAttribute("data-unverified", filing.dataset.filing !== "pass");
      form.dispatchEvent(new Event("filing"));
    }
    measured();
    const section = results().querySelector("#simulation");
    if (filing) {
      verdict(filing.dataset.filing);
    } else if (section && !section.hasAttribute("data-skipped")) {
      verdict(section.dataset.state);
    } else {
      verdict(first);
    }
  };

  let waiting = null;
  document.addEventListener("fx:before", (event) => {
    if (event.target.id === "simulation-results") {
      running += 1;
      gate();
      measured(false);
      verdict("run");
      clearTimeout(waiting);
      waiting = setTimeout(() => {
        const note = document.createElement("p");
        note.className = "mt-12 text-muted";
        note.textContent = "Simulating every case…";
        results().replaceChildren(note);
      }, 300);
    }
  });
  document.addEventListener("fx:finally", (event) => {
    if (event.target.id !== "simulation-results") return;
    running -= 1;
    if (running === 0) clearTimeout(waiting);
    gate();
  });
  document.addEventListener("fx:error", (event) => {
    if (event.detail.error?.name === "AbortError") return;
    // Said where the result would have been.
    const note = document.createElement("p");
    note.className = "mt-6 text-muted";
    if (event.target.id === "simulation-results") {
      verdict(null);
      note.textContent = "Could not simulate it.";
      results().replaceChildren(note);
    } else if (event.target.matches("[data-timing-pending]")) {
      note.textContent = "Could not measure the timing.";
      event.target.replaceChildren(note);
    }
  });
  // The checks' Timing stage, measured after the page loaded, says how it
  // came out once it has: passing when synced, else a warning, opened.
  const timed = () => {
    const timing = results().querySelector("#check-timing [data-timing]");
    const stage = results().querySelector("#check-timing");
    const pill = results().querySelector('[data-stage="timing"]');
    if (!timing || !stage || !pill) return;
    const synced = timing.dataset.synced === "true";
    const [state, mark, tone] = synced
      ? ["pass", "✓", "tone-good"]
      : ["warn", "!", "tone-warn"];
    pill.dataset.state = state;
    pill.classList.replace("tone-plain", tone);
    pill.querySelector("span").textContent = mark;
    const summary = stage.querySelector("summary");
    const icon = summary.querySelector("span");
    icon.textContent = mark;
    icon.classList.replace("tone-plain", tone);
    summary.lastElementChild.textContent = timing.dataset.summary ?? "";
    stage.open = !synced;
  };
  // A swap replaces its target, so fixi tells the document, with the
  // target it replaced.
  document.addEventListener("fx:swapped", (event) => {
    const { cfg } = event.detail;
    if (cfg.target.id === "simulation-results") settled();
    else if (cfg.target.matches?.("[data-timing-pending]")) {
      measured();
      timed();
    }
  });

  const ask = () => {
    if (key() === asked) return;
    asked = key();
    results().dispatchEvent(new Event("redraw"));
  };
  category.addEventListener("change", ask);
  measured();
  gate();
  verdict(first.state);
  // fixi takes up the panel on DOMContentLoaded, after this script runs.
  document.addEventListener("DOMContentLoaded", ask);
}

// The date field's boxes, year, month, and day: each takes digits alone and
// moves on to the next once full, or when a separator is typed after a
// digit in it, so `2021-5-7` and `20210507` both fill all three; a month or
// day of one digit gains its zero on leaving. Backspace in an empty box
// goes back to the one before, and a whole date, pasted, is spread across
// them.
for (const field of document.querySelectorAll("[data-date]")) {
  const boxes = [...field.querySelectorAll("input")];
  // Allow any precision from year to full date, without gaps.
  const precision = () => {
    const [year, month, day] = boxes;
    year.required = Boolean(month.value || day.value);
    month.required = Boolean(day.value);
  };
  precision();
  field.addEventListener("input", precision);
  const padded = (box) => {
    if (box.maxLength === 2 && /^[1-9]$/.test(box.value)) {
      box.value = `0${box.value}`;
    }
  };
  const spread = (text) => {
    const parts = text.match(/\d+/g) ?? [];
    boxes.forEach((box, i) => {
      box.value = (parts[i] ?? "").slice(0, box.maxLength);
      padded(box);
    });
    precision();
    const next = boxes.find((box) => box.value.length < box.maxLength);
    (next ?? boxes.at(-1)).focus();
  };
  boxes.forEach((box, i) => {
    // Whether a digit was typed since the box was entered, so a separator
    // right after moving on by filling the box before is no second move.
    let typed = false;
    box.addEventListener("focus", () => {
      typed = false;
      // What is there is selected, so typing replaces it.
      box.select();
    });
    box.addEventListener("blur", () => padded(box));
    box.addEventListener("keydown", (event) => {
      if (["-", "/", "."].includes(event.key)) {
        event.preventDefault();
        if (typed && box.value) boxes[i + 1]?.focus();
      } else if (event.key === "Backspace" && box.value === "" && i > 0) {
        event.preventDefault();
        const before = boxes[i - 1];
        before.focus();
        before.value = before.value.slice(0, -1);
        precision();
      }
    });
    box.addEventListener("paste", (event) => {
      const text = event.clipboardData.getData("text");
      if (/\d+\D+\d+/.test(text)) {
        event.preventDefault();
        spread(text);
      }
    });
    box.addEventListener("input", () => {
      box.value = box.value.replace(/\D/g, "").slice(0, box.maxLength);
      typed = box.value !== "";
      if (box.value.length === box.maxLength) boxes[i + 1]?.focus();
    });
  });
}

// A description's mentions: typing @ and the start of a name offers the
// players the site credits whose names start with it, then those holding
// it, in a menu at the text cursor, of the options the page holds for
// them. Arrow keys move through it, Enter or Tab picks, and Escape closes
// it; picking writes the name in full.
for (const field of document.querySelectorAll("[data-mentions]")) {
  const text = field.querySelector("textarea");
  const menu = field.querySelector('[role="listbox"]');
  const options = [...menu.querySelectorAll('[role="option"]')];
  const named = (option) => option.dataset.name.toLowerCase();
  let shown = [];
  let active = -1;
  let start = 0;

  // The `@name` being typed before the cursor, if any.
  const typing = () => {
    if (text.selectionStart !== text.selectionEnd) return null;
    const before = text.value.slice(0, text.selectionStart);
    const match = /(^|[^A-Za-z0-9_])@([A-Za-z0-9_]{0,16})$/.exec(before);
    return match && { at: before.length - match[2].length - 1, name: match[2] };
  };

  // Where the cursor is in the box, from a copy of its text up to there
  // laid out the same way.
  const caret = () => {
    const style = getComputedStyle(text);
    const copy = document.createElement("div");
    for (const property of [
      "boxSizing", "width", "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
      "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth",
      "fontFamily", "fontSize", "fontWeight", "lineHeight", "letterSpacing", "tabSize",
    ]) {
      copy.style[property] = style[property];
    }
    Object.assign(copy.style, {
      position: "absolute", visibility: "hidden", whiteSpace: "pre-wrap", overflowWrap: "break-word",
    });
    copy.textContent = text.value.slice(0, text.selectionStart);
    const mark = document.createElement("span");
    mark.textContent = "\u200b";
    copy.append(mark);
    field.append(copy);
    const place = {
      top: mark.offsetTop + mark.offsetHeight - text.scrollTop,
      left: mark.offsetLeft,
    };
    copy.remove();
    return place;
  };

  const highlight = (index) => {
    active = index;
    for (const option of options) {
      const chosen = option === shown[index];
      option.setAttribute("aria-selected", String(chosen));
      if (chosen) {
        text.setAttribute("aria-activedescendant", option.id);
        option.scrollIntoView({ block: "nearest" });
      }
    }
    if (index < 0) text.removeAttribute("aria-activedescendant");
  };

  const close = () => {
    menu.hidden = true;
    text.setAttribute("aria-expanded", "false");
    shown = [];
    highlight(-1);
  };

  const open = () => {
    const found = typing();
    if (!found) return close();
    const wanted = found.name.toLowerCase();
    const starting = options.filter((option) => named(option).startsWith(wanted));
    const holding = options.filter(
      (option) => !named(option).startsWith(wanted) && named(option).includes(wanted),
    );
    shown = [...starting, ...holding].slice(0, 8);
    if (shown.length === 0) return close();
    start = found.at;
    // Those that fit, in the order they fit; the rest hidden.
    for (const option of options) option.hidden = !shown.includes(option);
    menu.append(...shown);
    const place = caret();
    menu.style.top = `${Math.min(place.top, text.offsetHeight) + 4}px`;
    menu.style.left = `${Math.min(place.left, Math.max(0, text.offsetWidth - 160))}px`;
    menu.hidden = false;
    text.setAttribute("aria-expanded", "true");
    highlight(0);
  };

  const pick = (index) => {
    const name = shown[index]?.dataset.name;
    if (name === undefined) return;
    const end = text.selectionStart;
    const after = text.value.slice(end);
    const space = /^[A-Za-z0-9_]/.test(after) || after.startsWith(" ") ? "" : " ";
    text.setRangeText(`@${name}${space}`, start, end, "end");
    close();
    text.focus();
  };

  text.addEventListener("input", open);
  text.addEventListener("click", open);
  text.addEventListener("blur", close);
  text.addEventListener("keydown", (event) => {
    if (menu.hidden || event.isComposing) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      const step = event.key === "ArrowDown" ? 1 : -1;
      highlight((active + step + shown.length) % shown.length);
    } else if (event.key === "Enter" || event.key === "Tab") {
      event.preventDefault();
      pick(active);
    } else if (event.key === "Escape") {
      event.preventDefault();
      close();
    }
  });
  // Pressing, not clicking, so the box keeps its focus.
  menu.addEventListener("mousedown", (event) => {
    event.preventDefault();
    const option = event.target.closest('[role="option"]');
    if (option) pick(shown.indexOf(option));
  });
}
