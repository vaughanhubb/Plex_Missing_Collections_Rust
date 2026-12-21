// Helpers that more than one module uses.

export const SHOW_STATUS_LABELS = {
  missing: "Missing seasons",
  partial: "Missing episodes",
  complete: "Complete",
  error: "Unmatched",
};
export const COLLECTION_STATUS_LABELS = { missing: "Incomplete", complete: "Complete", error: "Error" };

export function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

export function posterUrl(type, id) {
  return `http://poster.localhost/${type}/${id}`;
}

/** A poster frame that shows the title until the image loads. */
export function poster(type, result) {
  const frame = el("span", "poster");
  const image = el("img");
  image.alt = "";
  image.loading = "lazy";
  image.addEventListener("load", () => image.classList.add("loaded"));
  image.addEventListener("error", () => image.remove());
  image.src = posterUrl(type, result.id);
  frame.append(el("span", "placeholder", result.title), image);
  return frame;
}
