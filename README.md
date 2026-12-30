<p align="center">
  <img src="site/favicon.svg" width="72" alt="MC-Stress logo">
</p>

<h1 align="center">MC-Stress</h1>

<p align="center">
  <b>Load and stress testing for Minecraft servers, written in Rust.</b><br>
  Raw-protocol bots on tokio · live axum dashboard · breaking-point detection
</p>

<p align="center">
  <a href="https://onlydehbest.github.io/MC-Stress/">Website</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#bot-models">Bot models</a> ·
  <a href="#supported-versions">Versions</a>
</p>

---

MC-Stress spawns hundreds of lightweight bots that join your server like real players: in batches, spreading out from spawn, walking, sprinting and loading chunks. A web dashboard streams bots online, server latency and kicks in real time, and flags the **breaking point**, the load at which your server starts to struggle.

There are no headless game clients and no Node runtime. Each bot is a small async task that speaks the Minecraft protocol directly, so the load lands on the server and not on the machine running the test.

## Features

- **Raw protocol clients**: handshake, login, configuration and play states implemented by hand on tokio, with compression, keep-alives, pings, teleport confirms, chunk batch acknowledgements, resource packs, respawn and reconfiguration handled per bot.
- **Multi-protocol**: 1.20.2 to 26.4.1. The server version is detected through Server List Ping, or you can pin a protocol manually.
- **World simulation**: bots parse the chunks they receive, apply gravity and collisions, find paths with A*, avoid hazards, step, jump and swim.
- **Player activity**: chat, commands, arm swings, block mining, attacks on nearby mobs and item use, each on a timer.
- **Stress modules**: join/quit churn, periodic teleports, creative flight, block building and projectiles, stacked on any bot model.
- **Seven bot models**: from a parked connection to a sprinting explorer that streams fresh chunks.
- **Live dashboard**: separate MSPT, TPS, bots and ping charts with a shared cursor and CSV export, breaking point, kicks and errors, pushed over WebSocket every second. Light and dark theme, English and Italian, laid out for phones too.
- **Breaking-point detection**: flags the load at which the server stays below 18 TPS or ping exceeds twice the baseline plus 60 ms for 12 seconds, or bots start being kicked or lost.
- **Private link**: a random access key protects the dashboard, so you can reach it safely from your phone.
- **Single binary**: the dashboard is embedded at compile time, with nothing extra to deploy.

## Quick start

Requires a recent [Rust toolchain](https://rustup.rs).

```bash
git clone https://github.com/OnlyDehBest/MC-Stress
cd MC-Stress
cargo run --release
```

On startup MC-Stress generates a random access key and prints a **private link**. On a desktop it also opens the dashboard in your browser. On a headless server (such as a VPS) it prints a second link with the machine's IP address, which you can open from your phone or PC:

```
  MC-Stress is running. Private links (keep them secret):

  This machine:   http://localhost:3000/?key=WVewFhV9MdlMY6IxQ0f6WSSl
  Phone / PC:     http://203.0.113.10:3000/?key=WVewFhV9MdlMY6IxQ0f6WSSl
```

Open the link once: the browser keeps the key in a cookie, so you can bookmark the dashboard. Requests without the key get `401 Access denied`, including the API and the WebSocket. Set the target server and press **Start**. Stop MC-Stress with `Ctrl+C`.

### Windows

Double-click `mc-stress.exe`: a console opens with the private link and the dashboard opens in your browser. Closing the console stops the tool. To build the executable yourself, run `cargo build --release` on Windows, or cross-compile from Linux with `gcc-mingw-w64-x86-64` installed:

```bash
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu
```

The executable is not signed, so Windows SmartScreen asks for confirmation the first time.

| Environment variable | Effect |
|---|---|
| `PORT=8080` | Listen on another port (default `3000`) |
| `MC_STRESS_KEY=yourSecretKey` | Use a fixed key (8+ letters or digits) so the link survives restarts |
| `NO_BROWSER=1` | Never try to open a browser |

```bash
PORT=8080 MC_STRESS_KEY=myLongSecretKey123 cargo run --release
```

> The dashboard is served over plain HTTP, so anyone who can see your traffic can read the key. Use a long key, and on untrusted networks prefer an SSH tunnel (`ssh -L 3000:localhost:3000 user@server`).

### Server requirements

- `online-mode=false` in `server.properties`.
- Whitelist off (recent servers enable it by default).
- `max-players` at least as high as the number of bots.
- `connection-throttle: -1` in `bukkit.yml` (`paper-global.yml` on Paper 26.4+), otherwise fast ramps from one IP are refused.
- Optional, for MSPT on the dashboard (1.20.5+): give one bot operator rights (`op Bot_1`). The server sends tick times to operators only. In offline mode anyone can join with that name, so `deop` it after the test.
- Bots follow vanilla-like movement, but anti-cheat plugins have not been tested against them. Exempt the bot nickname or disable the movement checks if you see kicks.

> Only stress-test servers you own or are authorised to test.

## Configuration

Every option is set from the dashboard.

| Option | Default | Description |
|---|---|---|
| Host / Port | `localhost` / `25565` | Target server |
| Nickname | `Bot` | Prefix for bot usernames |
| Protocol | auto | Auto-detect via Server List Ping, or force a protocol number |
| Bots | `120` | Total number of bots to connect |
| Batch | `10` | Bots added per step |
| Interval ms | `2000` | Delay between batches |
| View distance | `8` | Chunks requested by each bot |
| Spread s | `6` | Time spent dispersing from spawn |
| Bot model | `sentry` | See [Bot models](#bot-models) |
| Chat message | off | Sent periodically by every bot |
| Command | off | Run periodically by every bot (no leading `/` needed). Separate several with `;` and they rotate |
| Swing | off | Periodic arm swings |
| Mine | off | Break a block next to the bot |
| Attack | off | Hit the nearest mob or player in reach |
| Interact | off | Use the held item |
| Actions every s | `5` | Interval for all of the actions above |
| Attack every s / Mine every s | same | Separate interval for attacks and mining |

## Auto reconnect

Bots that are kicked or lose the connection join again, after 5 s by default. The wait doubles (up to 60 s) until a session lasts a minute, and a bot gives up after 10 attempts in a row that never get in. Turn it off to see how many bots the server drops and keeps out. The breaking point counts each lost bot once.

## Stress modules

Modules load the server harder than a real player would and stack on any bot model. All are off by default.

| Module | What it does | What it loads | Needs op |
|---|---|---|---|
| Join/quit every s | Bots leave after about this long (±50%) and rejoin 3-6 s later | Logins, player data, join/quit handlers of plugins | no |
| Teleport every s | Moves every bot to a random place within the range | Chunk generation, loading and saving | yes |
| Flight | Creative flight at about 21 blocks/s, at y=220 | Continuous chunk streaming | yes |
| Build | Places a block next to the bot and breaks it | Block updates, light, item entities | yes |
| Throw | Throws snowballs or eggs; eggs also hatch chickens | Entities and mob AI | yes |

Only the first bot needs operator rights (`op Bot_1`): it sends `gamemode`, `item replace` and the teleports for all the others, and it never leaves during join/quit. Without flight, a teleport drops the bot from y=200 instead of using `spreadplayers`, which would freeze the server while it searches for the surface. The bot is switched to creative before the jump and back to survival only 2 s after it has reported solid ground, so it is never kicked for flying while the server is still generating the destination. Teleports are still the heaviest module: older versions can stall for seconds, so start with a long interval. While the server is silent for 3 s, bots hold back commands, chat and actions.

With op-only modules enabled, every bot is switched to survival (creative with Flight). They generate terrain, change blocks and leave chickens behind: run them on a copy of your world. Churn and teleports make MSPT and TPS spikes expected, so read the breaking point with that in mind.

## Bot models

Listed from lightest to heaviest server cost:

| Model | Behaviour |
|---|---|
| `idle` | Connects only and holds at spawn |
| `sentry` | Disperses, then holds position (default) |
| `spread` | Disperses 4× wider, then holds |
| `wanderer` | Disperses, then wanders gently |
| `movement` | Constant in-place movement at 20 Hz |
| `runner` | Roams constantly at walking speed (4.3 blocks/s), streaming chunks |
| `voyager` | Travels at sprinting speed (5.6 blocks/s) for maximum chunk load |

## Supported versions

| Version | Protocol | | Version | Protocol |
|---|---|---|---|---|
| 1.20.2 | 764 | | 1.21.6 | 771 |
| 1.20.4 | 765 | | 1.21.8 | 772 |
| 1.20.6 | 766 | | 1.21.9 | 773 |
| 1.21.1 | 767 | | 1.21.11 | 774 |
| 1.21.3 | 768 | | 26.1 | 775 |
| 1.21.4 | 769 | | 26.2 | 776 |
| 1.21.5 | 770 | | 26.3 | 777 |
| | | | 26.4 | 778 |
| | | | 26.4.1 | 779 |

Checked against live Paper servers: 1.20.4, 1.21.1, 1.21.4, 1.21.8, 1.21.11, 26.1.2, 26.2, 26.3, 26.4 and 26.4.1. The other rows use packet tables that have not been run against a server.

If the server reports a protocol that is not in the table, MC-Stress uses the closest older one, which works only if the server accepts it (ViaVersion / ViaBackwards). 

New 26.4 servers ship with `white-list=true`: set it to `false` on the test server, or every bot that is not an operator is kicked with `not_whitelisted`.

### Behind a proxy

A proxy such as Velocity reports its own newest version, not the one of the backend servers. When the server answers for several versions, auto detection joins once as `Bot_0` and, if it is turned away for the wrong version, switches to the version named in the kick. Set `login-ratelimit = 0` in `velocity.toml`, or most bots are refused.

SRV records are not resolved: enter the real address and port of the server.

### Folia

Bots work on Folia, but it does not send tick-time samples, so there is no MSPT. Read the region tick times on the server.

### Adding a version

Packet IDs, block collision shapes and entity categories are generated into `src/versions/tables.rs`; do not edit that file by hand.

```bash
JAVA_HOME=/path/to/jdk-25 tools/official.py out 26.1.2 26.2 26.3 26.4 26.4.1
tools/generate.py path/to/minecraft-data/data out
```

`tools/official.py` downloads the official server jar and extracts the data from it. `tools/generate.py` takes versions up to 1.21.11 from [minecraft-data](https://www.npmjs.com/package/minecraft-data). Packet layouts can change too, so test a new version against a real server.

## HTTP API

The dashboard is a thin client over a small API, which you can also script against:

| Method | Path | Description |
|---|---|---|
| `POST` | `/api/start` | Start a run (JSON body, camelCase fields) |
| `POST` | `/api/stop` | Stop the run and disconnect all bots |
| `GET` | `/ws` | WebSocket that pushes live stats and log lines |

```bash
curl -X POST http://localhost:3000/api/start \
  -H 'Cookie: mcs_key=YOUR_KEY' \
  -H 'Content-Type: application/json' \
  -d '{"host":"localhost","port":25565,"target":200,"step":10,"intervalMs":2000,"mode":"runner"}'
```

Every request needs the key, either as the `mcs_key` cookie or by visiting `/?key=…` first:

```bash
curl -X POST http://localhost:3000/api/stop -H 'Cookie: mcs_key=YOUR_KEY'
```

Other fields: `reconnect` (default `true`), `reconnectDelaySeconds` (default `5`), `protocol`, `nickname`, `chatMessage`, `command`, `swing`, `mine`, `attack`, `interact`, `attackIntervalMs`, `mineIntervalMs`, `modules` (`churnSeconds`, `teleportSeconds`, `teleportRange`, `flight`, `build`, `buildIntervalMs`, `throw`: `off`/`snowball`/`egg`, `throwIntervalMs`).

Omitted fields use these defaults: `target` 20, `step` 5, `intervalMs` 3000, `viewDistance` 8, `spreadSeconds` 6, `mode` `sentry`, `actionIntervalMs` 5000.

## Project layout

```
src/
  main.rs        axum server, routes, metrics loop
  access.rs      private-link access key
  browser.rs     startup links, browser opening
  swarm.rs       bot orchestration and ramp-up
  breaking.rs    breaking-point detection
  stats.rs       live counters, TPS meter
  bot/           one task per bot: connection, inbound, outbound
  protocol/      VarInt, packet framing, compression, NBT
  versions/      per-version protocol tables (tables.rs is generated)
  world.rs       chunk parsing, shared chunk cache, block states
  physics.rs     gravity, collisions, jumping, swimming
  pathfind.rs    A* over the parsed world
  behaviour.rs   movement decisions for each bot model
  model.rs       bot models and movement profiles
  modules.rs     stress modules and the operator bot that drives them
  reconnect.rs   wait and give-up policy for bots that were kicked
  entities.rs    tracking of attackable entities
  slp.rs         Server List Ping (version detection, latency)
  text.rs        kick reason formatting
  limits.rs      open file limit
tools/           protocol table generation
public/          dashboard (embedded into the binary)
site/            project website (GitHub Pages)
```

## Disclaimer

MC-Stress is not affiliated with Mojang Studios or Microsoft. Minecraft is a trademark of Mojang Synergies AB.
