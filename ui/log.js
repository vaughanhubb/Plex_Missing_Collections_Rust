import { COLLECTION_STATUS_LABELS, SHOW_STATUS_LABELS, el } from "./dom.js";

const TYPES = {
  show: ["TV", SHOW_STATUS_LABELS],
  collection: ["Movies", COLLECTION_STATUS_LABELS],
};

export function createLog(area, onSelect) {
  const scroller = el("div", "scroller");
  const table = el("table", "log");
  const head = table.createTHead().insertRow();
  for (const heading of ["Library", "Name", "Status", "Details"]) {
    const cell = el("th", "", heading);
    cell.scope = "col";
    head.append(cell);
  }
  const body = table.createTBody();
  const empty = el("p", "empty", "Run a scan to see the log here.");
  scroller.append(table, empty);
  area.append(scroller);

  function row(library, name, status, label, details) {
    const line = body.insertRow();
    line.insertCell().textContent = library;
    line.insertCell().append(name);
    line.insertCell().append(el("span", `badge ${status}`, label));
    line.insertCell().textContent = details;
    empty.hidden = true;
  }

  return {
    result(type, result) {
      const [library, labels] = TYPES[type];
      const name = el("button", "link", result.title);
      name.type = "button";
      name.addEventListener("click", () => onSelect(type, result, name));
      row(library, name, result.status, labels[result.status], result.description);
    },
    unmatched(title, error) {
      row("Movies", title, "error", "Unmatched", error);
    },
    message(text) {
      row("", "", "info", "Info", text);
    },
    clear() {
      body.replaceChildren();
      empty.hidden = false;
    },
  };
}
