// All animation helpers. Durations and easing come from the custom properties in motion.css.

export function slideDirection(fromIndex, toIndex) {
  return Math.sign(toIndex - fromIndex);
}

const reduced = () => matchMedia("(prefers-reduced-motion: reduce)").matches;

function timing(name) {
  const style = getComputedStyle(document.documentElement);
  return {
    duration: parseFloat(style.getPropertyValue(name)),
    easing: style.getPropertyValue("--ease").trim(),
  };
}

export function moveMarker(marker, tab) {
  marker.style.setProperty("--x", `${tab.offsetLeft}px`);
  marker.style.setProperty("--scale", tab.offsetWidth / 100);
}

/** Shows `incoming` at once. The animation is decoration and never delays input. */
export function slideAreas(outgoing, incoming, direction) {
  for (const area of outgoing.parentElement.children) {
    area.getAnimations().forEach((animation) => animation.cancel());
    area.classList.remove("active", "leaving");
    area.inert = area !== incoming;
  }
  incoming.classList.add("active");
  if (reduced()) {
    incoming.animate([{ opacity: 0 }, { opacity: 1 }], timing("--dur-fade"));
    return;
  }
  const options = timing("--dur-area");
  const offset = (sign) => ({ transform: `translateX(${sign * 64}px)`, opacity: 0 });
  const rest = { transform: "none", opacity: 1 };
  outgoing.classList.add("leaving");
  outgoing.animate([rest, offset(-direction)], options).finished
    .then(() => outgoing.classList.remove("leaving"), () => {}); // A rejection means a newer change took over.
  incoming.animate([offset(direction), rest], options);
}

/** Runs `change`, then moves the visible items from their old positions and fades out the removed ones. */
export function glide(scroller, items, change) {
  scroller.querySelectorAll(".ghost").forEach((ghost) => ghost.remove());
  if (reduced()) {
    change();
    return;
  }
  const view = scroller.getBoundingClientRect();
  const visible = (rect) => rect.height > 0 && rect.bottom > view.top && rect.top < view.bottom;
  const before = new Map();
  for (const item of items) {
    const rect = item.getBoundingClientRect(); // Includes a running glide, so a new one starts from there.
    if (visible(rect)) before.set(item, rect);
  }
  items.forEach((item) => item.getAnimations().forEach((animation) => animation.cancel()));
  const scrollTop = scroller.scrollTop;
  change();
  const options = timing("--dur-glide");
  for (const item of items) {
    const old = before.get(item);
    if (item.hidden) {
      if (old) fadeGhost(scroller, item, old, view, scrollTop, options);
      continue;
    }
    const rect = item.getBoundingClientRect();
    if (old) {
      const dx = old.left - rect.left;
      const dy = old.top - rect.top;
      if (dx || dy) item.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], options);
    } else if (visible(rect)) {
      item.animate([{ opacity: 0 }, { opacity: 1 }], options);
    }
  }
}

function fadeGhost(scroller, item, rect, view, scrollTop, options) {
  const ghost = item.cloneNode(true);
  ghost.hidden = false;
  ghost.inert = true;
  ghost.className = "ghost";
  ghost.setAttribute("aria-hidden", "true");
  ghost.style.setProperty("left", `${rect.left - view.left}px`);
  ghost.style.setProperty("top", `${rect.top - view.top + scrollTop}px`);
  ghost.style.setProperty("width", `${rect.width}px`);
  scroller.append(ghost);
  ghost.animate([{ opacity: 1 }, { opacity: 0 }], options).finished.then(() => ghost.remove(), () => {});
}

const counters = new WeakMap();

export function countTo(node, target) {
  cancelAnimationFrame(counters.get(node));
  const from = Number(node.textContent) || 0;
  if (reduced() || from === target) {
    node.textContent = target;
    return;
  }
  const { duration } = timing("--dur-count");
  let start;
  const step = (now) => {
    start ??= now;
    const progress = Math.min((now - start) / duration, 1);
    node.textContent = Math.round(from + (target - from) * (1 - (1 - progress) ** 3));
    if (progress < 1) counters.set(node, requestAnimationFrame(step));
  };
  counters.set(node, requestAnimationFrame(step));
}

let transition;
let namedPoster;

/** Moves the transition name to `element`. Two elements with the same name would stop every later morph. */
function namePoster(element) {
  namedPoster?.style.removeProperty("view-transition-name");
  namedPoster = element;
  element?.style.setProperty("view-transition-name", "poster");
}

/** Runs `change`, and morphs the element `from` into the element `to` where the web view can. */
export function morph(from, to, change) {
  transition?.skipTransition();
  if (!document.startViewTransition || reduced() || !from || !to) {
    transition = null;
    namePoster(null);
    change();
    return;
  }
  namePoster(from);
  const current = document.startViewTransition(() => {
    if (transition === current) namePoster(to); // A newer morph can own the name already.
    change();
  });
  transition = current;
  current.ready.catch(() => {}); // A skipped transition rejects; the change still happens.
  current.finished.finally(() => {
    if (transition === current) namePoster(null);
  });
}
