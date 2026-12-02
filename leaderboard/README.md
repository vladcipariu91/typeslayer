# Leaderboard data

These files are the leaderboard. They are written by the workflow in
`.github/workflows/leaderboard.yml`, one commit per accepted run, and read by
the game. Do not edit them by hand unless you are removing a run.

| File | Contents |
|---|---|
| `days/<date>.json` | Each player's best run of that day (UTC). |
| `alltime.json` | Each player's best run ever. |

Entries are sorted best first. To remove a run, delete its entry from both
files and commit.
