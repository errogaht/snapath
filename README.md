# Snapath

Send photos and files from a mobile web app to a Linux Wayland desktop.
The receiver saves all files directly in the destination directory (adding a random prefix on name conflicts) and copies absolute paths to the clipboard in selection order.

## How it works

The desktop long-polls a self-hosted Rust signalling service over HTTPS. On each send it discovers private IPv4 addresses for Wi-Fi and Ethernet and answers the browser's WebRTC offer. The phone establishes a direct encrypted data channel. There is no STUN, TURN or file relay. Both peers need access to signalling and a working local UDP route. Client isolation or restrictive firewalls can block transfers.

One installation supports one receiver and one shared phone key. Trust the server operator and anyone who has the key. They can initiate uploads and replace clipboard contents. Review pasted text before executing commands. The server sees addresses, SDP and authentication headers. Never log credentials, publish the QR code or commit runtime configuration.

## Build and configure

Use a current stable Rust compiler and install wl-clipboard on the desktop. Build on a compatible Linux target for each machine.

```sh
cargo test --locked
cargo build --locked --release
install -Dm755 target/release/snapath ~/.local/bin/snapath
~/.local/bin/snapath setup
```

Enter your own HTTPS origin without a path, absolute destination and network interface. Auto selects names beginning with wl, en or eth. Configuration lives in ~/.config/snapath/config.json. Running setup again preserves keys.

## Server

1. On the desktop, run the following in a private directory outside the checkout. Choose a free loopback port.

   ```sh
   umask 077
   { echo PORT=18736; ~/.local/bin/snapath server-env; } > server.env
   ```

2. Transfer server.env securely to /opt/snapath/server.env on your server, owned by root with mode 0600. Install target/release/signal as /opt/snapath/signal (0755). Copy web to /opt/snapath/web. Keep credentials outside the web root.
3. Install signal.service under /etc/systemd/system as snapath-signal.service. Run systemctl daemon-reload and systemctl enable --now snapath-signal.
4. Point your DNS record at the server. Include Caddyfile.example in Caddy, replacing the SITE and PORT placeholders with your hostname and loopback port. Validate the configuration and reload Caddy. Use a dedicated origin.
5. For key rotation, stop the receiver, move the config to protected storage, repeat setup, replace server.env, restart both services and pair again.

## Desktop and phone

```sh
install -Dm644 snapath.service ~/.config/systemd/user/snapath.service
systemctl --user daemon-reload
systemctl --user enable --now snapath
~/.local/bin/snapath pair
```

Open your site in Safari and use Share → Add to Home Screen. Launch the installed app, tap Привязать, allow camera access and scan the terminal QR. Frames are decoded locally using jsQR 1.4.0 (vendored under web/vendor with its license). Only pairing codes for this origin are accepted. Manual key entry is available if camera access is blocked. Keep the app open during a transfer. Repeat Camera to append photos. The selection stays in memory only. Use your terminal's paste shortcut after confirmation.

Restart the user service after setup changes. The clipboard requires an active Wayland session. The service processes one transfer at a time, up to 100 files and 2 GiB per batch, with a 30-minute session limit. Filenames are sanitized, numbered and truncated to 55 characters. Interrupted batches are removed on normal disconnect. After a crash, inspect hidden .part-* directories before deleting anything. Files are stored as supplied by the browser without conversion.
