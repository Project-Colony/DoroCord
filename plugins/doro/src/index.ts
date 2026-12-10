// Doro's head. Desktop fills a plugin SVG with one color, so the eyes are cut
// out of the face instead of drawn over it.
const FACE =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 36">' +
  '<mask id="eyes"><rect width="40" height="36" fill="#fff"/><circle cx="14" cy="22" r="2"/><circle cx="26" cy="22" r="2"/></mask>' +
  '<g mask="url(#eyes)">' +
  '<path d="M3 24c0-10 8-17 17-17s17 7 17 17c0 7-6 10-17 10S3 31 3 24z" fill="#fffafc" stroke="#e7c9da" stroke-width="1.6"/>' +
  '<ellipse cx="10" cy="26" rx="3" ry="1.8" fill="#f5a9cc"/><ellipse cx="30" cy="26" rx="3" ry="1.8" fill="#f5a9cc"/>' +
  '<circle cx="20" cy="7" r="5" fill="#f29233"/><path d="M20 3c1-3 5-4 7-3-2 2-5 3-7 3z" fill="#5fae6e"/>' +
  "</g></svg>";

// Doro's cheek pink, readable on dark and light themes.
const PINK = 0xfff5a9cc;

const LINES = [
  "Mochi time!",
  "You're doing great today.",
  "I brought an orange. Want half?",
  "Squish! Hello again.",
  "Drink some water, friend.",
  "I believe in you!",
  "Doro is happy to see you.",
];

const MENTION = /doro|mochi/i;

const settings = phoenix.settings.define({
  accountButton: {
    type: "switch",
    title: "Button in the account row",
    description: "Doro says something nice when pressed",
    default: true,
    onChange: (on) => sync("accountButton", on),
  },
  composerButton: {
    type: "switch",
    title: "Button in the message box",
    description: "Doro says something nice when pressed. It never types or sends anything.",
    default: true,
    onChange: (on) => sync("composerButton", on),
  },
  memberList: {
    type: "switch",
    title: "Next to names in the member list",
    default: true,
    onChange: (on) => sync("memberList", on),
  },
  messageHeaders: {
    type: "switch",
    title: "Next to names in messages",
    default: true,
    onChange: (on) => sync("messageHeaders", on),
  },
  who: {
    type: "select",
    title: "Who gets the mascot",
    description: "For the member list and message names",
    options: [
      { value: "off", label: "Nobody" },
      { value: "me", label: "Me" },
      { value: "friends", label: "Me and my friends" },
      { value: "everyone", label: "Everyone" },
    ],
    default: "me",
    onChange: () => refresh("memberList", "messageHeaders"),
  },
  messageRows: {
    type: "switch",
    title: "Under messages about Doro",
    description: 'A short line under messages that say "doro" or "mochi"',
    default: true,
    onChange: (on) => sync("messageRows", on),
  },
  serverTooltips: {
    type: "switch",
    title: "In server tooltips",
    default: true,
    onChange: (on) => sync("serverTooltips", on),
  },
  customSvg: {
    type: "text",
    multiline: true,
    title: "Custom SVG",
    description: "<svg ...> source under 64 KB that replaces Doro's face everywhere. It is drawn in one color.",
    default: "",
    onChange: (svg) => {
      face = customFace(svg);
      refresh(...(Object.keys(PLACES) as Place[]));
    },
  },
});

// The runtime draws no SVG of 64 KiB or more, so the size is counted in UTF-8.
function customFace(source: string) {
  const svg = source.trim();
  try {
    if (svg.startsWith("<svg") && encodeURIComponent(svg).replace(/%../g, "_").length < 64 * 1024) return svg;
  } catch {
    // A lone surrogate, which no SVG holds.
  }
  return FACE;
}
let face = customFace(settings.customSvg);
const icon = () => ({ svg: face, color: PINK });

const cheer = () =>
  phoenix.ui.notify({ title: "Doro", body: LINES[Math.floor(Math.random() * LINES.length)], accent: PINK });
const button = () => ({ icon: face, label: "Doro", onPress: cheer });

let me: string | undefined;
let friends = new Set<string>();
const shows = (userId: string) =>
  settings.who === "everyone" ||
  (settings.who !== "off" && userId === me) ||
  (settings.who === "friends" && friends.has(userId));
const nameDecoration = ({ userId }: { userId: string }): Phoenix.Rendered => shows(userId) && { icons: [icon()] };

const pad = (id: string) => id.padStart(20, "0");
const json = (path: string) => `json_extract(CAST(v AS TEXT), '$.${path}')`;
const sql = <Row>(query: string, ...args: string[]) => phoenix.stores.sql<Row>(query, ...args).catch(() => []);

// Desktop draws only the text of a line under a message, and hands the render
// no message, so the text comes from Phoenix's cache.
async function messageRow(ctx: Phoenix.MessageContext): Promise<Phoenix.Rendered> {
  const content =
    ctx.message?.content ??
    (await sql<{ content: string | null }>(
      `SELECT ${json("content")} AS content FROM messages WHERE k LIKE ? LIMIT 1`,
      `%:${pad(ctx.messageId)}`,
    ))[0]?.content;
  return MENTION.test(content ?? "") && { text: "Doro approves of this message", color: PINK, icons: [icon()] };
}

const PLACES = {
  accountButton: () => phoenix.ui.addAccountButton?.(button()),
  composerButton: () => phoenix.ui.addComposerButton?.(button()),
  memberList: () => phoenix.ui.addMemberDecoration?.({ render: nameDecoration }),
  messageHeaders: () => phoenix.ui.addMessageHeaderDecoration?.({ render: nameDecoration }),
  messageRows: () => phoenix.ui.addMessageAccessory?.({ render: messageRow }),
  serverTooltips: () => phoenix.ui.addServerTooltip?.({ render: () => ({ icons: [icon()] }) }),
};
type Place = keyof typeof PLACES;

const removers: Partial<Record<Place, () => void>> = {};

// A method this runtime lacks leaves its place empty.
function sync(place: Place, on: boolean) {
  const current = removers[place];
  if (on && !current) {
    removers[place] = PLACES[place]();
  } else if (!on && current) {
    current();
    delete removers[place];
  }
}
for (const place of Object.keys(PLACES) as Place[]) sync(place, settings[place]);

// Registering again draws everything anew with the current face and people.
function refresh(...places: Place[]) {
  for (const place of places) {
    if (!removers[place]) continue;
    sync(place, false);
    sync(place, true);
  }
}

// The signed-in user and their friends (relationship type 1), from Phoenix's
// cache. Right after the first login the cache is not there yet.
async function loadPeople() {
  for (const wait of [0, 3000, 10_000, 30_000]) {
    if (wait) await phoenix.sleep(wait);
    const [row] = await sql<{ id: string }>(`SELECT CAST(${json("id")} AS TEXT) AS id FROM meta WHERE k = 'me'`);
    if (!row?.id) continue;
    const rows = await sql<{ k: string }>(`SELECT k FROM relationships WHERE ${json("type")} = 1`);
    me = row.id;
    friends = new Set(rows.map(({ k }) => k.replace(/^0+/, "")));
    refresh("memberList", "messageHeaders");
    return;
  }
}
loadPeople();
phoenix.onAccountSwitch(() => loadPeople());

const { messageCreate, messageUpdate, relationshipAdd, relationshipRemove } = phoenix.gateway;
for (const sig of [relationshipAdd, relationshipRemove]) {
  if (sig) phoenix.on(sig, () => loadPeople());
}

// A line is drawn once per message, so a new message whose row came before
// the cache had it, or an edited one, is drawn again.
const redrawRow = (id: string) => (removers.messageRows as Phoenix.Remover | undefined)?.update?.(id);
if (messageCreate) phoenix.on(messageCreate, (message) => MENTION.test(message.content ?? "") && redrawRow(message.id));
if (messageUpdate) phoenix.on(messageUpdate, (message) => typeof message.content === "string" && redrawRow(message.id));
