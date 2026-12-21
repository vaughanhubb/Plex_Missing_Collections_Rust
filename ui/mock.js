// Invented data and a timer-driven scan. Stage 4 replaces this module with the Rust events.

const WORDS = ["Amber", "Hollow", "Northern", "Paper", "Silent", "Copper", "Winter", "Glass", "Distant", "Velvet"];
const NOUNS = ["Harbour", "Signal", "Orchard", "Lantern", "Meridian", "Foundry", "Tide", "Archive", "Summit", "Parish", "Circuit"];
const LONG_TITLE = "The Extraordinarily Long and Unabridged Chronicles of the Lighthouse Keeper's Second Cousin";

const name = (i) => `${WORDS[i % WORDS.length]} ${NOUNS[(i * 3 + Math.floor(i / WORDS.length)) % NOUNS.length]}`;
const range = (count, make) => Array.from({ length: count }, (_, i) => make(i));

function season(number, status) {
  const airedCount = 8;
  const gaps = status === "partial" ? 1 + (number % 3) : 0;
  return {
    number,
    name: number === 2 ? "The Return" : `Season ${number}`,
    status,
    airedCount,
    ownedCount: status === "missing" ? 0 : airedCount - gaps,
    missingEpisodes: range(gaps, (i) => ({
      number: airedCount - gaps + i + 1,
      title: name(number * 7 + i),
      airDate: `20${10 + (number % 15)}-0${i + 3}-14`,
    })),
  };
}

function show(i) {
  const kind = ["complete", "missing", "partial", "complete", "error"][i % 5];
  let statuses = [];
  if (kind === "complete") statuses = range(2 + (i % 4), () => "complete");
  if (kind === "partial") statuses = ["complete", "partial", "complete", "partial"].slice(0, 2 + (i % 3));
  if (kind === "missing") statuses = ["complete", i % 2 ? "partial" : "complete", "missing", "missing"];
  if (i === 1) statuses = ["complete", "partial", ...range(14, () => "missing")];
  const seasons = statuses.map((status, index) => season(index + 1, status));
  const missing = seasons.filter((s) => s.status === "missing");
  const partial = seasons.filter((s) => s.status === "partial");
  const episodes = partial.reduce((sum, s) => sum + s.missingEpisodes.length, 0);
  const parts = [];
  if (missing.length) parts.push(`Missing ${missing.map((s) => `Season ${s.number}`).join(", ")}`);
  if (episodes) parts.push(`${episodes} missing episode(s) (${partial.map((s) => `S${s.number}: ${s.missingEpisodes.length}`).join(", ")})`);
  return {
    id: 100 + i,
    title: i === 2 ? LONG_TITLE : name(i) + (i >= 110 ? ` ${Math.floor(i / 110) + 1}` : ""),
    year: 1998 + (i % 26),
    summary: kind === "error" ? "" : "A small crew keeps watch over a town that remembers more than it admits, one night at a time.",
    status: kind,
    description: kind === "error" ? "No TMDb match for this title" : parts.join(" | ") || "Complete",
    missingSeasonCount: missing.length,
    missingEpisodeCount: episodes,
    seasons,
  };
}

function collection(i) {
  const id = 5000 + i;
  const title = `${name(i + 40)} Collection`;
  if (i === 7) {
    return { id, title, overview: "", status: "error", description: "TMDb did not return this collection",
      ownedCount: 0, releasedCount: 0, missingCount: 0, movies: [] };
  }
  const size = i === 1 ? 9 : 2 + (i % 4);
  const movies = range(size, (n) => {
    let status = i % 3 === 0 || n === 0 ? "complete" : "missing";
    if (i % 4 === 2 && n === size - 1) status = "upcoming";
    return {
      id: id * 100 + n,
      title: `${name(i + 40)}${n ? ` ${n + 1}: ${name(i + n)}` : ""}`,
      releaseDate: status === "upcoming" ? null : `${1990 + i + n * 2}-06-12`,
      status,
    };
  });
  const owned = movies.filter((m) => m.status === "complete").length;
  const missing = movies.filter((m) => m.status === "missing");
  const released = owned + missing.length;
  return {
    id,
    title,
    overview: "Every film in this series follows the same stretch of coast across a different decade.",
    status: missing.length ? "missing" : "complete",
    description: missing.length
      ? `Missing ${missing.length} of ${released}: ${missing.map((m) => m.title).join(", ")}`
      : `Complete (${owned} of ${released} owned)`,
    ownedCount: owned,
    releasedCount: released,
    missingCount: missing.length,
    movies,
  };
}

function events(cards) {
  const shows = range(cards || 40, show);
  const collections = range(20, collection);
  const movies = collections.flatMap((c) => c.movies.filter((m) => m.status === "complete"))
    .map((m) => ({ type: "movie", title: m.title, error: null }));
  movies.push(...["Home Video 2009", "Untitled Short"].map((title) => ({ type: "movie", title, error: "No TMDb match" })));
  return [
    { type: "total", shows: shows.length, movies: movies.length },
    ...shows.map((result) => ({ type: "show", result })),
    ...movies,
    { type: "collectionsFound", count: collections.length },
    ...collections.map((result) => ({ type: "collection", result })),
    { type: "finished", outcome: "completed" },
  ];
}

export function createScan(scanId, cards, onEvent) {
  const queue = events(cards);
  const [perTick, wait] = cards ? [100, 16] : [2, 90];
  let timer;
  let next = 0;
  const tick = () => {
    for (const event of queue.slice(next, next + perTick)) onEvent({ ...event, scanId });
    next += perTick;
    if (next < queue.length) timer = setTimeout(tick, wait);
  };
  timer = setTimeout(tick, 300);
  return {
    cancel() {
      clearTimeout(timer);
      onEvent({ type: "finished", outcome: "cancelled", scanId });
    },
  };
}
