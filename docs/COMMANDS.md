# Commands and events

Everything the interface can ask of the app. The code is
`src-tauri/src/commands.rs`, `src-tauri/src/update.rs` and
`crates/core/src/session.rs`.

```js
const { invoke } = window.__TAURI__.core;     // withGlobalTauri is on
const { listen } = window.__TAURI__.event;    // the data is in event.payload
```

The page is plain files in `ui/`, with no build step. The CSP allows scripts and
fonts from the app only: **no inline scripts** (an inline import map is one) and
nothing from the internet. All sizes are in **bytes**, all times in **seconds
since 1970**. Names and paths come from the drive: never put them in HTML
unescaped. A command that fails rejects with a message (a string) fit to show.

Actions take only ids that the app handed out, never paths.

## Types

```jsonc
// View: the whole state
{
  "scanning": false,
  "scannedAt": 1798230000,      // null: no complete scan, so the numbers are partial or missing
  "disk": { "capacity": 0, "used": 0, "free": 0, "low": false },  // used + free = capacity
  "areas": [ { "area": "Videos", "bytes": 0 } ],
  "apps": [ { "name": "Chats", "package": "com.chat", "bytes": 0 } ],    // Android, biggest first; already in the Apps area
  "appsHidden": false,          // Android without "usage access": apps are inside `unscanned`
  "unscanned": 0,               // used space in no area and not in the bin (system etc.); 0 until scannedAt
  "binBytes": 0,                // still counts as used until emptied
  "findings": [ /* Finding, biggest first */ ],
  "week": { "status": "notYet" },   // "Comes back next week"
  // or:  { "status": "since", "since": 1797600000,
  //        "areas": [ { "area": "Videos", "bytes": 0 } ],                  // growth only, biggest first
  //        "largestNew": { "name": "a.mp4", "area": "Videos", "bytes": 0 } }  // or null
  "unreadable": 0               // folders and files that could not be read
}
```

`area` is one of `Videos`, `Photos`, `Downloads`, `Apps`, `Documents`, `Audio`,
`Other`. Areas with nothing in them may be missing.

```jsonc
// Finding
{
  "id": "3f9a0c1d2e4b5a69",   // the same in every scan for the same group and file
  "group": "twin",            // big | twin | old | left | blur
  "name": "film (1).mp4",
  "area": "Downloads",
  "bytes": 5000,              // what binning it takes (for a set: without the kept photos)
  "note": "Also in Videos",
  "path": "/home/u/Downloads/film (1).mp4",
  "thumb": false,             // a photo or video: ask thumbnail(id), which may say null
  "estimate": null,           // big only: rough size after shrinking. Say "about"
  "sure": true,               // false: the user should look first; don't preselect
  "kept": [ /* Shown */ ],    // twin: the copy that stays. set: the photos that stay
  "set": [],                  // blur, similar photos: all of them
  "keep": []                  // indices into set that stay
}
// Shown
{ "name": "film.mp4", "path": "/home/u/Videos/film.mp4", "bytes": 5000, "thumb": false }
```

A `blur` finding is either a set of similar photos (`set` not empty; at least one
always stays) or one out-of-focus photo (`set` empty; binning takes that photo).

```jsonc
// BinEntry
{ "id": "1798230000-42-0", "name": "old.zip", "path": "/home/u/Downloads/old.zip",
  "area": "Downloads", "bytes": 6000, "binned": 1798230000, "expires": 1800822000, "daysLeft": 30 }
// Failure
{ "id": "…", "message": "This file changed since the last scan, so it was left alone." }
```

## Commands

| Command | Arguments | Returns |
|---|---|---|
| `permission_check` | | `{ "granted": true }`. Always true on Linux |
| `permission_request` | | nothing. Opens Android's "All files access" page; check again when the app is visible |
| `scan_start` | | nothing, at once; events follow. Does nothing during a scan |
| `scan_cancel` | | nothing; `scan-cancelled` follows |
| `state` | | View |
| `apps_request` | | nothing. Opens Android's "Usage access" page |
| `apps_refresh` | | View with the apps measured again, without a scan |
| `bin_findings` | `{ ids: [findingId] }` | `{ "added": [BinEntry], "failed": [Failure] }` (`Failure.id` is a finding id) |
| `choose_keepers` | `{ id, keep: [index] }` | the changed Finding. `keep` must not be empty |
| `bin_list` | | `[BinEntry]`, newest first |
| `bin_restore` | `{ ids: [binId] }` | `{ "restored": [binId], "failed": [Failure] }` |
| `bin_empty` | `{ ids: [binId] }` | `{ "freed": 0 }`. **For good: ask first.** Pass the ids the user saw |
| `send_to_vidsize` | `{ ids: [findingId] }` | `{ "sent": 2, "missing": false }`. `missing`: VidSize is not there. Videos only |
| `thumbnail` | `{ id, list?: "kept" \| "set", index? }` | a `data:image/jpeg` address, or null (HEIC, …). Videos give a frame: on Linux only if `ffmpeg` is installed |
| `update_check` | | `{ "available": true, "version": "0.1.1", "notes": "…" }` |
| `update_install` | | `{ "ok": true, "message": "…" }`. Only from an Install button, after a check |
| `update_settings_get` | | `{ "autoCheck": true }`. Call `update_check` at start only if on |
| `update_settings_set` | `{ autoCheck }` | the same shape |

Every file command rejects on Android until permission is granted.

After `bin_findings`, `bin_restore` or `bin_empty`, call `state` for the new
list and numbers. Binning one finding can take others off the list (those
leaning on the same file); putting it back brings them back. A finding can be
acted on once. In one `bin_findings` call, a finding that would remove the copy
or photo another one keeps is refused.

Sending a video changes nothing here. VidSize does not report back yet, so
there is no shrink or sent state to show.

## Events

| Event | Payload |
|---|---|
| `scan-progress` | `{ "stage": "files", "files": 0, "bytes": 0, "done": 0, "total": 0 }`. `stage`: `files` (counts `files`, `bytes`; total unknown), `leftovers`, `copies`, `photos` (count `done` of `total`) |
| `scan-results` | View, partial. Replace the list: a file may move to another group as more is learned |
| `scan-done` | View, complete |
| `scan-cancelled` | View, partial (`scannedAt` null) |
| `scan-failed` | `{ "message": "…" }` |
| `low-space` | `{ "free": 0 }`, after a scan when under 10% (or 10 GB) is free |

## For the mockup's `core.js`

Its group keys are the same. Its own events map to: `bin` after `bin_findings`
(use `added`), `back` after `bin_restore`, `empty` after `bin_empty`. `shrink`
and `grow` wait for VidSize to report back; `sent` for Boxcar.

## Not there yet

- Low-space notification while Sweep is closed **on Linux**: nothing runs then.

## Low-space notification (Android)

After the first finished scan, Sweep schedules a check about twice a day and
asks once to show notifications (Android 13+). It warns once each time free
space falls under 10% or, on a large drive, 10 GB; tapping opens Sweep. It only
warns and never deletes. There is no command or event for it.
- "Frees X here" via Boxcar.
