# app-sample-portal

A sample app from [cpecontainers](https://github.com/cpecontainers): a
read-only status page for the subscriber, served from the gateway.

It shows the gateway's model, software version and uptime, its
interfaces and their addresses, the devices on the home network, and the
Wi-Fi networks. It reads all of that from the gateway's own data model
through the USP Broker, as a client, using standard TR-181 paths, so
the same build shows the same page on any gateway that lets it.

It is a sample of two things: an app that serves the home network
instead of reporting to the ISP, and an app that reads the gateway's
data model instead of adding to it. It is built from the
[cpecontainers app template](https://github.com/cpecontainers/app-template)
on the [usp](https://github.com/cpecontainers/usp) library.

## It cannot change anything

The page is read-only by construction, not by configuration:

- The server answers `GET` on three paths: `/`, `/status.json` and
  `/style.css`. Any other method is refused with 405 and any other
  path with 404. Queries are ignored.
- The only USP request the app makes is a Get. There is no code in it
  that sends a Set, an Add, a Delete or an Operate.
- Nothing is written to storage.

A page that manages the gateway is a different app with a different
risk, and this is not the start of one.

## What it is careful about

A web server on a gateway is reachable by everything on the home
network, and some of what it shows was typed by strangers: a device
names itself, and a neighbour names their SSID.

- Every value is escaped for HTML and for JSON, and clipped to 128
  characters. Tables are clipped to 256 rows.
- The page has no script. The response forbids scripts, frames and
  other origins with a Content-Security-Policy.
- A request's head is read up to 4 KB within 3 seconds, one connection
  at a time. A slow client costs its timeout and nothing more.
- The gateway is read at most once a refresh period, however many
  people are looking.
- A password can be set. It is checked on every path.

Two things it does not do. It serves plain HTTP, since a TLS library
is about a megabyte and a gateway has no certificate a browser trusts,
so the password and the page cross the home network in the clear. And
it shows device names and addresses to anyone who can reach it, which
with no password is everyone on that network.

## Settings

Environment variables, set at install.

| Variable | Sets | Default |
|---|---|---|
| `PORTAL_PORT` | Port to listen on | 8080 |
| `PORTAL_TITLE` | The page's title | `My connection` |
| `PORTAL_PASSWORD` | A password for HTTP Basic. Any user name is accepted. Unset, the page is open | none |
| `PORTAL_REFRESH_SECONDS` | How long a reading is kept, and how often the page reloads, 5 to 3600 | 15 |
| `PORTAL_USP_SOCKET` | The Broker's socket for clients | `/var/run/usp/broker_agent_path`, then `/run/usp/broker_agent_path` |

## What it reads

| Section | Paths |
|---|---|
| Gateway | `Device.DeviceInfo.` `Manufacturer`, `ModelName`, `SoftwareVersion`, `UpTime` |
| Interfaces | `Device.IP.Interface.*.` `Name`, `Status`, `IPv4Address.*.IPAddress` |
| Devices | `Device.Hosts.Host.*.` `HostName`, `IPAddress`, `Active` |
| Wi-Fi networks | `Device.WiFi.SSID.*.` `SSID`, `Status` |

Interfaces with no name and the loopback are left out, and a network
on two bands is shown once. A section the gateway refuses or does not
have says so on the page and is `null` in the JSON. It is not shown
as empty.

`/status.json`, from a prplOS gateway, shortened:

```json
{"gateway":{"Manufacturer":"qemu-standard-pc-q35-ich9-2009","Model":"QEMU Standard PC (Q35 + ICH9, 2009)","Software version":"5.2.1","Uptime":"719"},"interfaces":[{"name":"eth1","status":"Up","addresses":["10.0.1.10"]},{"name":"br-lan","status":"Up","addresses":["192.168.1.1"]}],"devices":[{"name":"PC-ID-40c4b272","address":"","active":false}],"wifi":[{"name":"prplOS","status":"Down"},{"name":"prplOS-guest","status":"Down"}]}
```

Where the Broker's socket for clients is not in the container, the app
still serves, and says: "The gateway's data model cannot be read from
here."

## Install

The app needs the Broker's sockets in its container and a network the
home's devices can reach it on.

On prplOS:

```
Device.SoftwareModules.InstallDU(
  URL="docker://ghcr.io/cpecontainers/app-sample-portal:<version>-amd64",
  UUID="<a version 5 UUID>",
  ExecutionEnvRef="generic",
  HostObject=[{Source="/var/run/usp", Destination="/run/usp", Options="type=mount,bind,create=dir"}],
  NetworkConfig={AccessInterfaces=[{Reference="Lan"}],
                 PortForwarding=[{Interface="Lan",ExternalPort=8080,InternalPort=8080,Protocol="TCP"}]},
  EnvVariable=[{Key="PORTAL_PASSWORD",Value="<password>"}])
```

The tag names the gateway's architecture. A release's plain tag,
`<version>`, is a multi-architecture image, which prplOS 5.2.1 cannot
pull; `<version>-amd64`, `<version>-arm64` and `<version>-armv7` each
name one architecture's image by itself.

The container gets an address on the gateway's container bridge, and
on prplOS 5.2.1 a device on the home network reached the page there.
That address can change at every install. The `PortForwarding` entry
above also puts the page on the gateway's own LAN address, port 8080,
which is the one to give people: on prplOS a device in the home reached
it there. TR-181 2.22 names the same thing `PortMapping`.

The app does not need `Wan`, and should not be given it.

## Footprint

| | |
|---|---|
| Binary, armv7 | 406 KB |
| Binary, aarch64 | 396 KB |
| Binary, x86_64 and the image | 432 KB |
| Resident memory, running on prplOS 5.2.1 | 340 KB |
| Threads | 1 |
| Writes to storage | none |

CI fails a binary over 1 MB.

## Where it has run

`compatibility.yaml` holds the records, both emulated in the
[cpe-labs](https://github.com/ispx-limited/cpe-labs) harnesses.

- **prplOS 5.2.1:** every section of the page filled from the gateway's
  data model. Password, 405 and uninstall behaved as described.
- **OpenWrt 24.10.8 with the iopsys stack:** the page is served, on the
  LAN bridge, and says the data model cannot be read. That build gives
  apps the Broker's socket for Services only, and its data model has no
  `Device.Hosts.`.

On prplOS the page was also fetched by a device on the home network,
the cpe-labs harness's `HOME_DEVICE`: at the container's address, and
with a port forwarding at the gateway's.

## What reading the data model means

On prplOS 5.2.1 a process holding the Broker's client socket was not
asked who it was, and could read everything asked of it here. The same
socket accepted writes from another tool. A gateway that mounts that
socket into an app's container is trusting the app with its data model,
whatever the app says about itself. This one only reads, and that is a
property of its code, not something the gateway enforced.

## Build

```bash
cargo run -- --once                         # one reading as JSON, then exit
docker build --target binaries -o out .     # static binaries per architecture
```

## Releases

Each release publishes static binaries for armv7, aarch64 and x86_64
with `SHA256SUMS` and a build provenance attestation each, and an image
for the same architectures at
`ghcr.io/cpecontainers/app-sample-portal:<version>`, signed with cosign's
keyless signing. `image.txt` on the release gives the image by digest.

Each architecture's image is also tagged by itself, `<version>-amd64`,
`<version>-arm64` and `<version>-armv7`, for gateways whose puller
cannot read a multi-architecture image. `images-by-architecture.txt` on
the release lists them by digest, and each is signed.

## Limitations

- Releases before 0.2.0 were signed when the organisation was named
  broadbandhub. To verify one, give
  `https://github.com/broadbandhub/app-sample-portal/` as the certificate identity.
- Plain HTTP, and the password is HTTP Basic.
- IPv4 addresses only, and no WAN section: nothing in the standard
  paths read here says which interface is the WAN.
- One connection at a time.
- English only.
- Not run through a reboot, on RDK-B, or on hardware.
