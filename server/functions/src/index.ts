// The Cloud Function. Everything interesting is in service.ts; this file only
// wires it to Firebase.

import { initializeApp } from "firebase-admin/app";
import { getFirestore } from "firebase-admin/firestore";
import { defineSecret } from "firebase-functions/params";
import { onRequest } from "firebase-functions/v2/https";

import { FirestoreStore } from "./firestore-store.ts";
import { handle } from "./http.ts";
import { Service } from "./service.ts";
import { Verifier } from "./verifier.ts";

/** Set once with: firebase functions:secrets:set TYPESLAYER_SECRET */
const SERVER_SECRET = defineSecret("TYPESLAYER_SECRET");

initializeApp();

let service: Service | undefined;

export const api = onRequest(
  {
    // Change this if most players are somewhere else.
    region: "europe-west1",
    secrets: [SERVER_SECRET],
    // A ceiling on how far a flood of requests can run up the bill.
    maxInstances: 5,
    memory: "256MiB",
    invoker: "public",
  },
  async (request, response) => {
    // Built on first use so the secret and the WebAssembly module are loaded
    // once per instance, not once per request.
    service ??= new Service(new FirestoreStore(getFirestore()), Verifier.load(), {
      secret: SERVER_SECRET.value(),
      now: () => new Date(),
    });
    const result = await handle(service, {
      method: request.method,
      path: request.path,
      query: request.query,
      body: request.body,
      ip: request.ip ?? "unknown",
    });
    response.status(result.status).set("Cache-Control", "no-store").json(result.body);
  },
);
