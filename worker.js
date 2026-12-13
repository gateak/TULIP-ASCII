// The site is static (./web). This Worker does four things:
//  1. sends a visitor who arrives over plain http to https;
//  2. keeps one short note, the one the phone widget shows: GET /api/now reads it, POST /api/now
//     (with the WRITE_TOKEN secret) changes it. /write is the little page the sender uses to do that;
//  3. keeps the letter the app shows at the end of the orchid's growing (Valentine's Day). GET /api/letter hands it out
//     only once its unlock time has passed, so nobody can read it early; POST /api/letter (with the token) sets it;
//  4. serves everything else as the files.
// The note lives in a Durable Object (the `Notes` class below), which the first deploy creates by itself.
// One-time setup, by hand: `npx wrangler secret put WRITE_TOKEN` (any long random string).

const MAX_LINE = 240;
const FLOWERS = ["tulips", "roses", "peony"];
const MAX_LETTER = 1500;
const UNLOCK = "2027-02-14T05:00:00.000Z";   // midnight at the start of 14 February in New York, unless the sender says otherwise

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.protocol === "http:" && url.hostname !== "localhost" && url.hostname !== "127.0.0.1") {
      url.protocol = "https:";
      return Response.redirect(url.href, 308);       // 308 keeps a POST a POST
    }
    if (url.pathname === "/api/now") return note(request, env);
    if (url.pathname === "/api/letter") return letter(request, env);
    return env.ASSETS.fetch(request);
  },
};

const store = (env) => env.NOTES.get(env.NOTES.idFromName("now"));

async function letter(request, env) {
  if (request.method === "OPTIONS") return new Response(null, { status: 204, headers: { ...CORS, "access-control-allow-headers": "authorization, content-type" } });
  const sent = (request.headers.get("authorization") || "").replace(/^Bearer\s+/i, "");
  const sender = !!env.WRITE_TOKEN && same(sent, env.WRITE_TOKEN);
  if (request.method === "GET") {
    const held = await (await store(env).fetch("https://notes/letter")).json();
    if (sender) return json({ ...held, sender: true });             // the sender sees it whatever the date
    const ready = held.text && Date.now() >= Date.parse(held.unlock);
    return json({ text: ready ? held.text : "", unlock: held.unlock });
  }
  if (request.method === "POST") {
    if (!sender) return json({ error: "no" }, 401);
    let body;
    try {
      body = await request.json();
    } catch {
      return json({ error: "send json" }, 400);
    }
    if (!body || typeof body !== "object") return json({ error: "send json" }, 400);
    const text = typeof body.text === "string" ? body.text.trim().slice(0, MAX_LETTER) : "";
    const when = Date.parse(body.unlock);
    const unlock = Number.isNaN(when) ? UNLOCK : new Date(when).toISOString();
    return json(await (await store(env).fetch("https://notes/letter-set", { method: "POST", body: JSON.stringify({ text, unlock }) })).json());
  }
  return json({ error: "method" }, 405);
}

async function note(request, env) {
  if (request.method === "GET") {
    return json(await (await store(env).fetch("https://notes/get")).json());
  }
  if (request.method === "POST") {
    const sent = (request.headers.get("authorization") || "").replace(/^Bearer\s+/i, "");
    if (!env.WRITE_TOKEN || !same(sent, env.WRITE_TOKEN)) return json({ error: "no" }, 401);
    let body;
    try {
      body = await request.json();
    } catch {
      return json({ error: "send json" }, 400);
    }
    if (!body || typeof body !== "object") return json({ error: "send json" }, 400);
    const line = typeof body.line === "string" ? body.line.trim().slice(0, MAX_LINE) : "";
    const flower = FLOWERS.includes(body.flower) ? body.flower : null;
    return json(await (await store(env).fetch("https://notes/set", { method: "POST", body: JSON.stringify({ line, flower }) })).json());
  }
  return json({ error: "method" }, 405);
}

// compare two strings without stopping at the first difference
function same(a, b) {
  const x = new TextEncoder().encode(a), y = new TextEncoder().encode(b);
  let d = x.length ^ y.length;
  for (let i = 0; i < Math.max(x.length, y.length); i++) d |= (x[i] || 0) ^ (y[i] || 0);
  return d === 0;
}

// the app's web view is not on this origin, so the letter (and only the letter) may be read from anywhere
const CORS = { "access-control-allow-origin": "*", "access-control-allow-methods": "GET, POST, OPTIONS" };

function json(data, status = 200) {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "content-type": "application/json", "cache-control": "no-store", "x-robots-tag": "noindex", ...CORS },
  });
}

// One object holds the one note.
export class Notes {
  constructor(state) {
    this.state = state;
  }
  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === "/letter-set") {
      const { text, unlock } = await request.json();
      const value = { text, unlock, updated: new Date().toISOString() };
      await this.state.storage.put("letter", value);
      return Response.json(value);
    }
    if (path === "/letter") {
      return Response.json((await this.state.storage.get("letter")) || { text: "", unlock: UNLOCK, updated: null });
    }
    if (path === "/set") {
      const { line, flower } = await request.json();
      const value = { line, flower, updated: new Date().toISOString() };
      await this.state.storage.put("now", value);
      return Response.json(value);
    }
    return Response.json((await this.state.storage.get("now")) || { line: "", flower: null, updated: null });
  }
}
