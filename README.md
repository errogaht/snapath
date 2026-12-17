![Snapath — Snap a photo on your phone. Paste its path on your laptop.](docs/images/cover.png)

<p align="center">
  <strong>Rust</strong>　·　iPhone PWA　·　Linux / Wayland　·　WebRTC　·　<a href="LICENSE">MIT</a>
</p>

<p align="center">
  <a href="#demo">See it in action</a>　 · 　<a href="#memory">Memory usage</a>　 · 　<a href="#install"><strong>Install Snapath ↓</strong></a>
</p>

Working in Codex and want to show it a circuit board, a meter reading, or a sketch on paper? Take a photo in Snapath, tap **Send**, then paste in your terminal. The file is already on your laptop, and its absolute path is on your clipboard.

<a id="demo"></a>

## From camera to terminal

![Snapath on a phone showing the camera button, two selected photos, and the clipboard confirmation](docs/images/workflow.png)

| 01 · Capture | 02 · Send | 03 · Paste |
| --- | --- | --- |
| Tap **Camera** for each shot, select several images from **Photos**, or add documents from **Files**. | Review the queue and tap **Send**. Keep the app open until the laptop confirms receipt. | Once Snapath confirms the paths were copied, use your terminal’s paste shortcut. |

*The screenshots use English labels for this guide. The app and setup prompts are currently in Russian.*

**One transfer, one line.** Select two photos and Snapath copies both paths in selection order, separated by a space. For example, with `/data/Snapath` as the destination, you can paste this line into a prompt.

```text
/data/Snapath/001-input.jpg /data/Snapath/002-output.jpg
```

All files go directly into the same folder. If a name is taken, Snapath adds a random prefix to the incoming file and leaves the original intact.

<a id="memory"></a>

## Memory usage

Both background services run in Rust. The laptop receiver uses **two Tokio worker threads** regardless of CPU count. On the phone, Snapath runs as a web app you can add to your Home Screen.

| Component | Idle memory (RSS) | Binary size |
| :--- | ---: | ---: |
| Laptop · `snapath` | **6.9 MiB** | 9.0 MiB |
| Server · `signal` | **5.8 MiB** | 6.2 MiB |

<details>
<summary>How we measured and how to check your own installation</summary>

These are individual Linux x86-64 measurements. The receiver was running a size-optimized Cargo release build on December 18, 2026. The signalling server was running a development build with debug symbols disabled on December 17, 2026. The laptop reading was taken after startup, before its first transfer. In a separate local test, the same receiver binary used 9.5 MiB RSS after receiving two JPEG files. Tokio can briefly start extra threads for blocking operations.

RSS includes resident shared pages. The figures exclude the browser, Caddy, and other processes. Memory use varies with transfer activity and how much code the OS keeps in RAM.

```sh
# Laptop
pid=$(systemctl --user show snapath -p MainPID --value)
grep '^Rss:' /proc/"$pid"/smaps_rollup
stat -c '%s bytes' ~/.local/bin/snapath

# Server
pid=$(systemctl show snapath-signal -p MainPID --value)
sudo grep '^Rss:' /proc/"$pid"/smaps_rollup
stat -c '%s bytes' /opt/snapath/signal
```

</details>

## Where your files go

```mermaid
flowchart LR
    P["Phone · PWA"] -. HTTPS .-> S["Self-hosted server · Rust"]
    L["Laptop · Rust"] -. HTTPS .-> S
    P ==>|"Files · WebRTC over LAN"| L
    L --> D["Destination folder"]
    L --> C["Paths on clipboard"]
```

**Your server** hosts the web app and helps the devices establish a connection. The laptop checks its private Wi-Fi and Ethernet IPv4 addresses for each transfer. Switch networks and Snapath picks up the new address automatically.

**Your files** travel directly from phone to laptop over an encrypted WebRTC data channel. The server sees connection details and authentication headers. It never relays the files. If the network isolates clients or blocks local UDP, the transfer stops.

<a id="install"></a>

## Install Snapath

You’ll need a Linux desktop running Wayland, `wl-clipboard`, stable Rust, a dedicated HTTPS hostname, and a server running Caddy. Both devices must be able to reach the server and each other over the local network. Each installation supports one laptop and a shared phone key.

### 1. Build and configure the receiver

Run these commands from the repository root. If your server uses a different CPU architecture, build `signal` separately for that target.

```sh
cargo test --locked
cargo build --locked --release -j 1
install -Dm755 target/release/snapath ~/.local/bin/snapath
~/.local/bin/snapath setup
```

Enter your HTTPS origin without a path, an absolute destination folder, and a network interface. The default `auto` mode selects interfaces starting with `wl`, `en`, or `eth`. Settings live in `~/.config/snapath/config.json`. Running setup again preserves your keys.

### 2. Start the server

On your laptop, create the server configuration in a private directory **outside the repository**. Choose an available loopback port.

```sh
umask 077
{ echo PORT=18736; ~/.local/bin/snapath server-env; } > server.env
```

Transfer the configuration securely. Install the following files on the server.

| Source | Destination | Permissions |
| --- | --- | --- |
| `server.env` | `/opt/snapath/server.env` | Root only, `0600` |
| `target/release/signal` | `/opt/snapath/signal` | `0755` |
| [web/](web/) | `/opt/snapath/web/` | Readable by Caddy |
| [signal.service](signal.service) | `/etc/systemd/system/snapath-signal.service` | `0644` |

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now snapath-signal
```

Point your hostname at the server. In the [Caddy example](Caddyfile.example), replace `{$SITE}` with the hostname and `{$PORT}` with the port you chose. Include the site in your Caddy configuration, validate it, reload Caddy, and open the site over HTTPS.

### 3. Enable autostart and pair your phone

On the laptop, return to the repository root and run the following commands.

```sh
install -Dm644 snapath.service ~/.config/systemd/user/snapath.service
systemctl --user daemon-reload
systemctl --user enable --now snapath
~/.local/bin/snapath pair
```

Open your site in Safari and select **Share → Add to Home Screen**. Launch Snapath from its icon, tap **Pair** in the top right, and allow camera access. Scan the QR code in your terminal with the in-app scanner. If the camera is unavailable, choose manual entry and type the key displayed below the code.

> [!IMPORTANT]
> Anyone with the phone key can send files and replace your clipboard contents. Use a server you trust. Keep QR codes, configuration files, and authentication headers private. Check pasted text before executing a command.

<details>
<summary>Transfer limits, settings, and recovery</summary>

- Send up to 100 files totalling 2 GiB per batch. The receiver handles one transfer at a time with a 30-minute session limit. The phone keeps the queue in memory.
- The receiver writes the bytes supplied by the browser without transcoding. It replaces special characters, truncates the original filename to 55 characters, and adds a sequence number.
- On disconnect, Snapath removes incomplete transfers. After a crash, inspect hidden `.part-*` directories before deleting anything.
- Clipboard access requires an active Wayland session. If copying fails, the received files stay in the destination folder.
- After changing settings with `snapath setup`, run `systemctl --user restart snapath`.
- To rotate keys, stop the receiver, move its configuration to secure storage, repeat setup, replace `server.env`, restart both services, and pair the phone again.

</details>

---

[MIT license](LICENSE) · Snapath decodes QR codes locally with [jsQR 1.4.0](web/vendor/jsQR.LICENSE).
