# Typeslayer leaderboard server

A single Firebase Cloud Function in front of Firestore. The game sends a
replay; the function re-runs it with the real game rules (compiled to
WebAssembly) and stores the score it gets. Nothing here trusts the client.

Nothing is deployed until you do the steps under "First deployment".

## What is in here

| Path | What it is |
|---|---|
| `functions/src/service.ts` | The rules: names, recovery codes, the daily seed, submitting, the boards. |
| `functions/src/verifier.ts` | Loads `wasm/verifier.wasm` and replays a run. |
| `functions/src/firestore-store.ts` | Storage in Firestore. |
| `functions/src/store.ts` | The storage interface and an in-memory version. |
| `functions/src/http.ts` | Maps requests to the service. |
| `functions/src/index.ts` | The Cloud Function itself. |
| `functions/src/dev-server.ts` | The same thing on your machine, no Firebase. |
| `functions/wasm/verifier.wasm` | `typeslayer-core` built for the server. Committed. |
| `build-wasm.sh` | Rebuilds that file from the Rust source. |
| `firestore.rules` | Denies all direct database access. |

## Try it locally (no Firebase account needed)

In one terminal, from `server/functions`:

```bash
npm install
```

```bash
npm run dev
```

In another, from the repository root:

```bash
TYPESLAYER_API=http://127.0.0.1:8787 cargo run --release -p frontend
```

The title screen now offers "Daily run (ranked)" and "Leaderboard". The local
server keeps everything in memory and forgets it when stopped.

## Tests

From `server/functions`:

```bash
npm test
```

That needs a Rust toolchain: the tests generate real replays with
`cargo run -p typeslayer-wasm --example bot_replay`.

To also test the Firestore code against the emulator (needs Java; downloads the
emulator on first use):

```bash
npm run test:firestore
```

## First deployment

These steps need your Google account, so they are yours to do. All commands
run from the `server` folder. `npx firebase` uses the copy of the Firebase CLI
that `npm install` put in `functions/node_modules`; nothing is installed
globally.

1. **Install the dependencies** (once):

   ```bash
   npm --prefix functions install
   ```

2. **Sign in.** This opens a browser.

   ```bash
   npx --prefix functions firebase login
   ```

3. **Create a project** at https://console.firebase.google.com (Add project).
   Any name; note the project ID it gives you. Analytics is not needed.

4. **Switch the project to the Blaze (pay as you go) plan.** In the console:
   the gear icon, Usage and billing, Details and settings, Modify plan. Cloud
   Functions cannot be deployed without it. At this game's scale the bill
   should stay at zero; see "Costs" below.

5. **Set a budget alert** while you are there (Google Cloud console, Billing,
   Budgets and alerts). An alert emails you; it does not stop spending.

6. **Point this folder at the project:**

   ```bash
   npx --prefix functions firebase use --add
   ```

   Pick the project and give it the alias `default`. This writes `.firebaserc`,
   which is git-ignored.

7. **Create the database.** Choose a region near your players; it cannot be
   changed later.

   ```bash
   npx --prefix functions firebase firestore:databases:create "(default)" --location=europe-west1
   ```

8. **Set the server secret.** It keys the daily seed, so keep it private and
   never change it mid-day. Generate one:

   ```bash
   openssl rand -base64 32
   ```

   and paste it when this asks:

   ```bash
   npx --prefix functions firebase functions:secrets:set TYPESLAYER_SECRET
   ```

9. **Deploy:**

   ```bash
   npx --prefix functions firebase deploy --only functions,firestore
   ```

   The output ends with the function's address, of the form
   `https://europe-west1-YOUR-PROJECT.cloudfunctions.net/api`.

10. **Check it answers:**

    ```bash
    curl https://europe-west1-YOUR-PROJECT.cloudfunctions.net/api/v1/daily
    ```

    You should get today's date, a seed and `"rulesVersion":2`.

11. **Tell the game.** Put that address, alone on one line, in
    `frontend/api-url.txt`, then build the game. Every copy built from then on
    talks to your server.

If you want the function somewhere other than `europe-west1`, change `region`
in `functions/src/index.ts` before deploying.

## When the game rules change

Any change to balance, the word list or game logic changes how a replay plays
out. Old copies of the game must then be refused, or their runs would be
scored wrongly.

1. Bump `RULES_VERSION` in `typeslayer-core/src/balance.rs`.
2. Rebuild the verifier:

   ```bash
   ./build-wasm.sh
   ```

3. Run the tests, deploy, and release the new game build.

Players on an old build are told "this version of the game is out of date" when
they try the daily run. Local play is unaffected.

## Costs

Free allowances from Firebase's pricing page (checked 2026-11-29):

| Item | Free | What uses it |
|---|---|---|
| Function calls | 2 million a month | Every request the game makes. |
| Firestore writes | 20,000 a day | About 3 per submission, 2 per new name. |
| Firestore reads | 50,000 a day | About 4 per submission, up to 11 per board view. |
| Firestore storage | 1 GiB | A score is a few hundred bytes. |

That is roughly 5,000 submissions and 4,000 board views a day before anything
is charged. `maxInstances: 5` in `index.ts` caps how many copies of the
function can run at once, which bounds what a flood of requests can cost.

## Looking after it

- **Remove a name or a score:** Firebase console, Firestore. Delete
  `players/<name in lower case>` and its entries under `keys` to free a name;
  delete a document under `days/<date>/scores` or `alltime` to remove a score.
- **Rate-limit counters** pile up in the `limits` collection, a few bytes
  each. To have Firestore clear them, add a TTL policy on `limits` using the
  field `expiresAt` (console, Firestore, TTL).
- **Limits** (names per address per day, submissions per player per day) are
  constants at the top of `functions/src/service.ts`.

## The API

All JSON. Errors are `{"error": "<code>", "message": "<for the player>"}`.

| Request | Body or query | Returns |
|---|---|---|
| `GET /v1/daily` | | `date`, `seed`, `rulesVersion` |
| `POST /v1/register` | `name` | `name`, `key`, `recoveryCode` |
| `POST /v1/recover` | `name`, `recoveryCode` | `name`, `key` |
| `POST /v1/recovery-code` | `key` | `name`, `recoveryCode` |
| `POST /v1/submit` | `key`, `date`, `replay` | `score`, `level`, `seconds`, `improved`, `best`, `rank`, `allTimeBest` |
| `GET /v1/top` | `board` (`daily` or `alltime`), `date`, `limit`, `name` | `entries`, `me` |
