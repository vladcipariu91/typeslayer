// A local stand-in for the Cloud Function: same request handling, but an
// in-memory database that forgets everything when it stops. For trying the
// game against a server without deploying anything.
//
//   npm run dev            (in server/functions)
//   TYPESLAYER_API=http://127.0.0.1:8787 cargo run -p frontend

import { createServer } from "node:http";

import { handle } from "./http.ts";
import { Service } from "./service.ts";
import { MemoryStore } from "./store.ts";
import { Verifier } from "./verifier.ts";

const port = Number(process.env.PORT ?? 8787);
const service = new Service(new MemoryStore(), Verifier.load(), {
  secret: process.env.TYPESLAYER_SECRET ?? "local-development-secret",
  now: () => new Date(),
});

const server = createServer(async (request, response) => {
  const url = new URL(request.url ?? "/", "http://localhost");
  const chunks: Buffer[] = [];
  let size = 0;
  for await (const chunk of request) {
    size += (chunk as Buffer).length;
    if (size > 256 * 1024) {
      response.writeHead(413).end();
      return;
    }
    chunks.push(chunk as Buffer);
  }
  let body: unknown;
  try {
    body = chunks.length > 0 ? JSON.parse(Buffer.concat(chunks).toString("utf8")) : undefined;
  } catch {
    body = undefined;
  }
  const result = await handle(service, {
    method: request.method ?? "GET",
    path: url.pathname,
    query: Object.fromEntries(url.searchParams),
    body,
    ip: request.socket.remoteAddress ?? "unknown",
  });
  response.writeHead(result.status, { "Content-Type": "application/json", "Cache-Control": "no-store" });
  response.end(JSON.stringify(result.body));
});

server.listen(port, "127.0.0.1", () => {
  console.log(`typeslayer dev server on http://127.0.0.1:${port} (in-memory; rules version ${service.daily().rulesVersion})`);
});
