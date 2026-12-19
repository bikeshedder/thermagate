# <img src="logo.svg" height="64px" style="height: 1.5em; vertical-align: bottom"> Thermagate

This software is designed to work for the **Daikin Altherma 3 H HT ECH<sub>2</sub>O (ETSXB16P50D)**. It should be mostly compatible with other Daikin and ROTEX heat pump models that utilize a CAN bus for communication purposes.

Daikin heat pumps that don't use a CAN bus are **NOT** supported. If your heat pump does have built-in WiFi it is a newer/different model and uses a completely different communication technology.

[![Discord Chat](https://img.shields.io/discord/1343615469776666747?style=for-the-badge&logo=discord&logoColor=white&label=Discord%20Chat&color=%237289D7)](https://discord.gg/vwkFcfGRmM)

## Disclaimer

**⚠️ This software is provided "as is," without any warranty, including merchantability, fitness for a particular purpose, or noninfringement. The authors are not liable for any claims, damages, or liabilities. Use at your own risk.**

This is an independent project, unaffiliated with Daikin Industries, Ltd., or any of its affiliates. All trademarks are the property of their respective holders, and no affiliation or endorsement is implied.

This software is an original work, developed independently without reliance on or use of any third-party or proprietary code, intellectual property, or trade secrets. Any resemblance to other software is coincidental.

## Screenshots

<p>CAN Bus Monitor</p>
<img src="screenshots/can-monitor.png" alt="CAN Bus Monitor">

## Prerequisites

This projects requires just a CAN bus interface that is connected to your indoor unit with a bitrate of 20000. This project was designed as a single binary that can be copied either to a Raspberry PI or used as an alternative software on the RoCon G1 Gateway hardware.

While this software is useful on its own it really shines when combined with a MQTT Broker (e.g. [Mosquitto](https://mosquitto.org/)) and [Home Assistant](https://www.home-assistant.io/) for visualization and control purposes.

## Installation instructions

A GitHub action takes care of building binaries for both Linux AMD64 and Linux ARMv7. You can find the releases in the [Releases](https://github.com/bikeshedder/thermagate/releases) section of this project.

## Configuration file

The `thermagate` command comes with a `default-config` command that will print the default configuration. You can pipe that output to a `config.toml` and change it as needed:

```
thermagate default-config > config.toml
```

**👉 You probably want to change the `listen` address to something more relaxed such as `[::]:3000` (IPv6) or `0.0.0.0:3000` (IPv4) so it can be reached from the outside and modify the `[mqtt]` settings.**

The default configuration file can also be found in the sources: [`src/config/default.toml`](./src/config/default.toml)

### Params

thermagate picks the params itself, for every device it finds:

- **Values**: everything in the RoCon's Information menus, Statistics :: Total and the start screen, plus `current_error`, `room_temp` and `hot_water_active`. They are read every `[query] interval` (`mode` and `status_compressor` every 10 s, so compressor starts and defrosts are counted), kept in the history and published to MQTT and Home Assistant as sensors.
- **Settings**: every other readable param that can be written. They are read every `[query] settings_interval`, so changes made while thermagate wasn't running are found; a change made on the bus (the RoCon's control panel) is seen right away. Their changes are logged. A few of them are published as controls and read like values: `operating_mode`, the room and hot water temperature targets, `reduce_room_temp`, `room_temp_absent`, `load_hot_water`, `party` and `absent`.

Params that only repeat another one (`v`, `t_r`, `t_dhw`) aren't read.

```toml
[query]
interval = 30            # values, in seconds
settings_interval = 3600 # settings, in seconds
```

At startup thermagate scans the bus like the RoCon's bus scan: it asks every heat generator (`HG1`–`HG8`, "Kesselmodul"), mixer module (`HCM1`–`HCM15`, "Mischermodul") and operating module (`HC1`–`HC15`, "Bedienmodul") address for its module ID. Only the params of devices that answer are queried and published; `Outdoor` isn't scanned and is always used. External mixers (`HC2`/`HCM2` and up) get the mixer params. If `HG1` doesn't answer, the heat pump isn't ready yet, and thermagate scans again every 30 seconds. Found devices are kept. The "Bus scan" page of the web interface shows the result and scans again on request (`POST /api/v1/bus_scan`), e.g. after adding a module.

## MQTT topics

All topics start with the device ID from `[device] id` (default: `thermagate`):

| Topic | Content |
|---|---|
| `thermagate/availability` | `online` or `offline` |
| `thermagate/state/<device>/<param>` | the value, e.g. `thermagate/state/hg1/outside_temp` |
| `thermagate/command/<device>/<param>` | a new value for a writable param, e.g. `thermagate/command/hc1/max_feed_temp` ← `45` |

Device and param names are lowercase. Values are plain payloads (`5.3`, `true`, `Standby`), all retained. An empty payload means the value is unknown.

## Writing params

Params the catalog marks writable (the `write` column of `data/params.csv`) can be changed from the web interface (click the param: its dialog has the field and Save) and, if they are published, from Home Assistant and the command topic. thermagate checks the value against the param's range and steps, sends it to the device and reads it back after `[query] write_settle` (default 0.5 s): the value then shown is what the device holds. A value the device already holds isn't written again.

Write sparingly. The devices keep their settings in memory that wears with every write, so don't let an automation change a setting every few minutes.

## History

thermagate keeps a history in an SQLite database (`[history] path`, default `thermagate.db` in the working directory):

- **Settings changes**: every change of a writable param, with the old and the new value and who made it: the web interface, Home Assistant, another device on the bus (the RoCon's control panel), or `detected` (changed while nobody was watching, e.g. while thermagate wasn't running).
- **Statistics** of the values: min, average and max per minute (kept 14 days), per 5 minutes (kept a year) and per hour (kept forever) of measurements; the transitions of states (`mode`, `status_compressor`); the values of counters (energy, run times).
- **Derived values**, recorded like measurements and published like values (MQTT `thermagate/state/hg1/heat_power`, web API device `derived`): `delta_t` (supply − return, while water flows), `heat_power` (volume flow × delta T), `feed_deviation` (supply − target while heating), `hc2_feed_deviation` (mixer circuit). 
- **The heat pump's monthly statistics**, read once a day, so they are kept beyond its 12 months.

```toml
[history]
enabled = true
path = "/var/lib/thermagate/thermagate.db"
flush_interval = 900   # seconds; a power cut loses at most this much
max_skew = 20          # seconds the samples of a derived value may be apart
timezone = "Europe/Berlin"  # of days and months; default: the system's
retention_1m = 14      # days
retention_5m = 365     # days
```

The web API serves it (times in unix seconds; `from` and `to` default to the last 24 hours):

| Route | Returns |
|---|---|
| `GET /api/v1/history/series?device=hg1&param=outside_temp,return_flow_temp` | `[t, avg, min, max]` per bucket; `device=derived` for the derived values; `step=60\|300\|3600` picks the bucket length |
| `GET /api/v1/history/states?device=hg1&param=mode` | the state at `from` and each change |
| `GET /api/v1/history/summary` | compressor run time, starts and current run, defrosts, hot water cycles, counter deltas, COP, backup heater and estimated heat (kWh), outside temperature, delta T; with a meter its electricity and the heat by mode and the COPs (`electricity`) |
| `GET /api/v1/history/daily` | the same per local day |
| `GET /api/v1/history/standby` | the stretches with the pump running and nothing heating (compressor off past its run-on, backup heater off, at least 10 minutes): the mean flow, the heat pump's t-V − t-R and the external pair's delta T. The true delta T is about 0 then, so these are the sensors' offsets |
| `GET /api/v1/history/cycles` | the compressor's cycles that started in `from..to`: start, stop, end of the pump's run-on, mode, defrosts; with a meter the heat, electricity and COP of each. The compressor stops for a moment before a defrost and pauses for a few minutes after it: those stops don't end a cycle. `runs` are its parts: each defrost, from its start until the compressor heats again (mode `Defrost`), and the runs between them |
| `GET /api/v1/history/months` | the heat pump's monthly statistics |
| `GET /api/v1/settings_log?device=hc1&param=max_feed_temp` | settings changes, newest first |

### SD cards

The history is made to run for years from a Raspberry Pi's SD card. Samples are collected in RAM and written in one transaction per `flush_interval` (15 minutes): with the default params that is less than 10 MB a day, including SQLite's write-ahead log. On a clean shutdown (SIGTERM, Ctrl-C) everything is written. Some tips:

- Put the database on a disk that is mounted with `noatime`, e.g. `/var/lib/thermagate`, or on a USB SSD.
- The system's logging writes more than thermagate: make the journal volatile (`Storage=volatile` in `/etc/systemd/journald.conf`) or limit it, and keep `[log] level = "info"`.
- Without a real-time clock the Pi starts with an old time: nothing is recorded until the clock is past 2026-01-01.

## Electricity meter

The RoCon knows only an estimate of the electricity it uses. An external meter that publishes to MQTT (a Shelly, a Tasmota plug, a DS100 with a reader, …) gives the real figure. Add one `[[meter]]` block per meter:

```toml
[[meter]]
id = "outdoor"                  # a–z, 0–9 and _
measures = ["outdoor_unit"]     # outdoor_unit, indoor_unit, backup_heater
power = { topic = "ds100/power", unit = "W" }        # W or kW
energy = { topic = "ds100/energy", unit = "kWh" }    # Wh or kWh
```

A meter needs `power`, `energy` or both; thermagate derives the missing one, the power from the steps of the counter (over at least 30 s) or the energy by adding up the power since the start. A payload is either the number itself or JSON: `json` is a JSON pointer to the number, e.g. `json = "/ENERGY/Power"`. A meter that sends nothing for two minutes is unknown. The history keeps each meter's power and counter (`meter_<id>`); the summaries split its electricity by the heat pump's mode, a defrost counted toward the heating or hot water it interrupted in that mode's COP.

The live values show under the device `meter`: `power` (W) and `energy` (kWh) of all meters together, and with more than one meter each meter's `<id>_power`. `measures` says which parts of the heat pump a meter covers, so a meter on the outdoor unit alone is not compared with the heat output of the backup heater. With a meter there are two live COPs (also in Home Assistant): `derived/cop`, the heat output now over the metered power now, while the compressor runs and doesn't defrost; and `derived/cop_run`, the heat over the electricity of the compressor's run so far, from its start through the pump's run-on (it ends when the heat falls to 0.05 kW, at the latest 15 minutes after the stop), defrosts included: a stop around a defrost doesn't end it if the compressor starts again within 15 minutes. After a run `cop_run` keeps the last run's COP. The heat lags behind at the start of a run, so `cop_run` starts low and climbs; over the whole run it evens out.

## External sensors

Sensors of your own on the pipes (DS18B20s, Shelly, ESPHome, …) that publish to MQTT can be read too. Add one `[[sensor]]` block per sensor:

```toml
[[sensor]]
id = "hp_feed"                       # a–z, 0–9 and _
name = "Heat pump feed"              # shown in the UI
topic = "nrg/ds18b20/00000ff854d3"   # °C
# json = "/temperature"              # a JSON pointer, if the payload is JSON
# offset = -0.12                     # K, added to every reading
# stale_after = 120                  # s without a message: unknown
```

Their live values show under the device `sensor` (`sensor/<id>`, the offset applied), and the history keeps them. A retained value shows, but isn't recorded: it may be old.

**Calibrating:** put all sensors in the same water bath, or clip them onto the same pipe, for a while; the difference each shows to a reference is its offset. The Sensors page (under Tools) computes them from the last 10, 30 or 60 minutes against the reference you choose ("Pick automatically" takes the sensor closest to the mean of all) and shows the lines to put into the config.

**A heat meter:** a feed/return pair of them, named in a `[[heat_meter]]`, gives `derived/delta_t_ext` and `derived/heat_power_ext` (the RoCon's volume flow × their difference), recorded and in Home Assistant, next to the heat pump's own `heat_power_phx`. Comparing the two shows a sensor that is off. With a meter, the pair gets its own COPs too: `derived/cop_ext` and `derived/cop_run_ext` live, `ext` in the summaries' `electricity`, and `heatExt`/`copExt` for each cycle. The pair's heat also ends a run's run-on.

Outside the compressor's runs (start through run-on) heat counts 0 in the summaries and cycles unless the backup heater heats. With the compressor off the pump still moves the water through the outdoor unit, where it loses heat; for the heat pump's own sensors that loss is drowned by their offset (about −1.2 K, i.e. several kW at the standby flow). The heat meter's pair measures it instead: the summaries' `standbyLoss` (kWh) and `lossExt` (kW) of each standby period. Calibrate the pair on one pipe first, or the loss includes its offset. The dashboard then shows the pair's heat and COPs, the heat pump's own beside them; the Sensors page draws both delta Ts and lists the standby check.

```toml
[[heat_meter]]
id = "heat_pump"
name = "Heat pump"   # optional, shown in the UI
feed = "hp_feed"
return = "hp_return"
```

Only one heat meter for now: the volume flow is the heat pump's, so a pair on a mixer circuit would have nothing to measure with.

## Home Assistant

thermagate announces itself and every CAN device with published params as Home Assistant devices (MQTT device discovery). It is configured in `[home_assistant]`; every key is optional:

```toml
[home_assistant]
enabled = true
discovery_prefix = "homeassistant"
status_topic = "homeassistant/status"
entity_id_prefix = "thermagate"  # default: [device] id
```

Writable params become controls: a number (with the param's range and steps), a select, a switch, or a text for switching times (`06:00 - 22:00`, empty: not used); read-only params are sensors.

Home Assistant identifies the devices by their CAN address and the entities by their param ID, so a renamed param keeps its entity and history.

## Upgrading from thermagate 0.2

This version changes the configuration file, the MQTT topics and the Home Assistant entities. Upgrade like this, so your Home Assistant history is kept:

1. Stop thermagate 0.2.
2. Update the configuration file. `thermagate check-config` lists every key that moved:
   - `[mqtt] topic_prefix` → `[device] id`
   - `[hass] name` → `[device] name`
   - `[hass] object_id` → `[home_assistant] entity_id_prefix`, `[hass] discovery_prefix` → `[home_assistant] discovery_prefix`
   - `[features] hass` → `[home_assistant] enabled`
   - `[mqtt] keepalive` → `[mqtt] keep_alive`; `[mqtt] capacity` is gone
   - `[mqtt] username = ""` and `password = ""` → remove them for no login
   - `[query] params` → `[[params]]` tables
3. Run `thermagate migrate-hass --dry-run` to see what will change, then `thermagate migrate-hass`. It removes the old Home Assistant entities and their retained values from the broker.
4. Start `thermagate gateway`. The new entities get the old entity IDs, so Home Assistant continues their history and statistics.

`thermagate gateway` refuses to start while old entities are still on the broker. Things to know:

- thermagate 0.2 announced every param it saw on the bus. Only the values and the controls listed under [Params](#params) come back; `migrate-hass` lists the others.
- On/off params (e.g. `status_compressor`) become `binary_sensor.*` entities. Their old `sensor.*` history stays, but doesn't continue.
- Entity IDs you renamed in Home Assistant aren't kept.

## Uploading the software to the RoCon G1 Gateway

Please see [ROTEX RoCon G1 Gateway](./docs/ROTEX_RoCon_G1_Gateway.md) on how to gain access to that device.

While the gateway software can be installed parallel to the existing gateway software I highly recommend replacing the system entirely for reasons outlined in the document.

If you want to keep the existing gateway software for future reference you can also open the BeagleBone Black case and replace the SD card. This is also an option if some future update provided by Daikin disables the login shell or changes the password of the root user.

## Building from source

> 💡 If you want to *develop* Thermagate (rather than just build a release), see
> [CONTRIBUTING.md](./CONTRIBUTING.md). It covers the bundled Dev Container,
> local toolchain setup, and how to wire up a (virtual) CAN interface.

If you don't want to use the [binary release](https://github.com/bikeshedder/thermagate/releases) you can also build the code yourself:

1. Clone this repository
2. Install [Bun](https://bun.sh/) 1.4.5 or newer.
3. Install Rust 1.100 or newer following the [installation instructions](https://www.rust-lang.org/learn/get-started) from rust-lang.org.
4. Clone [Kiesel UI](https://github.com/bikeshedder/kiesel) into `kiesel/` and run `bun install` and `bun run build:lib` inside it – the frontend's component library isn't on npm yet.
5. Run `bun install` and `bun run build` from inside the `frontend` directory.
6. Run `cargo build --release` to build the binary or `cargo run` to run the code directly.

If you do want to build on your local workstation and just create a binary that can be run on a Raspberry PI or similar device you can also use [`cross`](https://crates.io/crates/cross) for cross compiling the binary.

1. `cargo install cross`
2. `cross build --release --target armv7-unknown-linux-musleabihf`
3. Copy the binary `target/armv7-unknown-linux-musleabihf/release/thermagate` to the target device.

## Raspberry PI 4 configuration

I use a Raspberry PI 4 with a Waveshare RS485 CAN HAT (B). The following instructions are only meant when using the very same hardware.

### Configure CAN hat

Edit `/boot/config.txt`

```
# Enable Waveshare RS485 CAN HAT (B)
# https://www.waveshare.com/wiki/RS485_CAN_HAT_%28B%29
dtparam=spi=on
dtoverlay=mcp2515-can0,oscillator=16000000,interrupt=25,,spimaxfrequency=1000000
dtoverlay=sc16is752-spi1,int_pin=24
```

Create `/etc/network/interfaces.d/can0`

```
auto can0
iface can0 can static
    bitrate 20000
```

After rebooting the Raspberry and hooking it up to the CAN-bus of the heat pump you should be able to run the Thermagate software with its default configuration.
