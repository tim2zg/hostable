# Connect Hostable and SecureWeb

Hostable can give a guest a public hostname when it deploys it and update the route when it replaces that guest. SecureWeb receives traffic for the hostname and forwards it to the guest's HTTP port. The gateway and manager run on the same machine and share a private control credential.

## Install a staged native SecureWeb gateway

The app starts a prepared LXC. The operator handles provisioning, data transfer, upgrades and tunnel routing. The route management integration below is optional and separate.

1. Back up the source gateway's configuration, keys, database and tunnel credentials privately. Prepare a stopped, unprivileged Alpine LXC with the gateway, relay and dependencies. Configure first boot to restore the backup once and reuse the data on later starts. Keep secrets out of shared templates. Disable automatic starts during cutover.
2. Configure [limited guest power](GUEST-POWER.md) with both exact identities in `HOSTABLE_POWER_GUESTS` as `type: "lxc"`. Keep `HOSTABLE_PVE_READ_ONLY=true` and audit access. Grant only `VM.PowerMgmt` on each guest to the Proxmox user and its privilege-separated token. Restart Hostable after environment changes.
3. Create `$HOSTABLE_DATA_DIR/secureweb-install.json` as a regular file owned by the Hostable service account, mode `0600`. Replace the example values with your inventory, gateway version and bare HTTPS origin. Generate a fresh marker suffix of 8–128 ASCII letters, digits, underscores or hyphens. Put the entire marker on its own line in the target's Proxmox description.

```json
{
  "source": {"vmid": 201, "node": "lab", "name": "old-gateway"},
  "target": {"vmid": 212, "node": "lab", "name": "new-gateway"},
  "marker": "hostable-secureweb-REPLACE_WITH_RANDOM_NONCE",
  "version": "1.2.3",
  "origin": "https://gateway.example.test"
}
```

Stop the source. Both guests must be stopped, unlocked, outside HA and on online nodes. Choose **Updates → Applications → Install SecureWeb**. Submission only confirms that Proxmox accepted the start request. Hostable separately checks for HTTP 200 and the expected `X-Gateway-Version` at `/healthz` over HTTPS without following redirects. For a private CA, set `HOSTABLE_SECUREWEB_APP_CA_CERT` to its PEM file on the manager.

Hostable reserves target starts for the app and blocks source starts while the target is active. Direct Proxmox actions bypass these guards. For rollback, verify the target has stopped before restarting the source to avoid duplicate tunnels.

## Try it on your machine

Use Linux, macOS, or WSL on a POSIX filesystem with Python 3, Rust 1.88, Node 22.21.1 and npm. On Debian/Ubuntu the native build also needs `build-essential pkg-config libssl-dev liblzma-dev`. Clone the matching feature branches side by side using an account with access to the private SecureWeb repository:

```sh
git clone --branch feature/hostable-secureweb https://github.com/tim2zg/hostable.git
git clone --branch feature/hostable-secureweb https://github.com/tim2zg/secureWeb.git
cd hostable
```

From the Hostable checkout, run:

```sh
python3 scripts/secureweb.py demo --secureweb ../secureWeb
```

The launcher starts a real manager and gateway with temporary storage and a disposable Proxmox fixture. It checks that the manager can create, read and remove a sample route. Visit the printed dashboard address and open **SecureWeb**. Stop the launcher to discard the demo. To run just the check and exit, add `--check`. The sample address is reserved for documentation. The Docker test below exercises forwarding to a live HTTP service.

## Connect a guest network

1. Build the matching gateway with `cargo build --release --locked -p secure-gateway --bin secure-gateway` from SecureWeb. Use a Hostable manager built from the matching source. Choose the application guest IP range the gateway should be allowed to reach. Prefer a guest subnet or individual guest `/32` addresses that exclude your management services.
2. From Hostable, as the account running both services, generate the connection settings outside both checkouts. Choose a persistent location and replace the example subnet with your own. You can repeat `--allow-target` for additional guest networks. Running the same command again preserves the credential and route database.

   ```sh
   python3 scripts/secureweb.py init \
     --directory "$HOME/.config/hostable-secureweb" \
     --allow-target 10.20.30.0/24
   ```

3. Start the gateway from its checkout. The generated environment file sets the traffic listener to `127.0.0.1:4180`, the management listener to `127.0.0.1:4181`, and the paths of the control token and SQLite route database.

   ```sh
   set -a
   . "$HOME/.config/hostable-secureweb/gateway.env"
   set +a
   ./target/release/secure-gateway
   ```

4. In a second shell, load the manager settings along with your normal Proxmox configuration. From the Hostable checkout with its dashboard and backend built:

   ```sh
   set -a
   . "$HOME/.config/hostable-secureweb/hostable.env"
   set +a
   ./backend/target/debug/backend start
   ```

   For an installed Linux service, add the generated settings to its service environment and restart it. With systemd, an additional `EnvironmentFile=/absolute/path/to/hostable.env` in the manager's `[Service]` section keeps its existing Proxmox settings. Give the gateway its own `gateway.env` through its service manager. Both processes need read access to the token, and the gateway needs write access to the route database directory.

5. Open **SecureWeb** in Hostable. Once connected, register a guest using its public hostname, VMID, internal IP and HTTP port. You can also select SecureWeb exposure in the deploy form. A connected status confirms the authenticated management connection.
6. Point the public hostname's DNS at your TLS edge and configure that edge to preserve the HTTP `Host` header and forward application traffic to port **4180**. Keep the management port **4181** on loopback. Open the guest's public HTTPS URL to verify DNS, the certificate and the application's response. Ordinary guest routes carry HTTP between SecureWeb and the guest. The Nextcloud Desktop encrypted transport uses its own connector and device profile.

## Check a connection

After starting both services, run the connection check as the account that owns the generated configuration directory:

```sh
python3 scripts/secureweb.py doctor --directory "$HOME/.config/hostable-secureweb"
```

The command reads the connection files, checks the gateway's traffic and management ports, and reports how many routes the management API confirms. A failed check exits with a nonzero status. You can run it on an existing installation while routes are serving traffic. To verify public DNS and TLS, open a registered application's HTTPS address from a client outside the gateway host.

| Symptom | What to check |
| --- | --- |
| The gateway is unconfigured or unreachable | Load `hostable.env` into the manager process, restart it, and check that its gateway URL uses the management port. |
| Authentication fails | The manager and gateway must read the same control token. Check file ownership and service permissions, then restart the processes after a token change. |
| A route is refused | Check the guest's IP against the configured target CIDRs, the VMID and the port. The gateway reserves local services and addresses. |
| The hostname returns 404 | Compare the hostname at the TLS edge with the registered domain and check that the edge preserves it. |
| The gateway returns 502 | Connect to the guest's private HTTP port from the gateway host and check the guest's service and firewall. |

Choose hostnames distinct from existing SecureWeb projects. The gateway reserves `/healthz`, `/metrics` and `/gateway/e2e-envelope` on the traffic listener. Restrict access to metrics at the edge. Applications that require WebSockets need an ingress that supports the protocol upgrade.

If an application generates redirects using the request scheme, configure its external HTTPS URL or enable `TRUST_PROXY_HEADERS=1` for SecureWeb. Enable this only when the trusted edge is the sole entry point and replaces any client-supplied `X-Forwarded-Proto` with the actual scheme. SecureWeb then forwards a single `http` or `https` value to the guest.

Preserve the private directory across restarts. To change the permitted networks, edit `SECUREWEB_HOSTABLE_ALLOWED_TARGETS` in `gateway.env` and restart SecureWeb. Before narrowing the list, remove or update routes outside the new networks in Hostable. SecureWeb checks stored targets when it starts.

Back up the route database with SQLite's backup facilities or while the gateway is stopped. Keep the control token in protected backup storage. The generated `hostable.env` and `gateway.env` contain paths to the credential.

To exercise actual forwarding, run `python3 tests/secureweb_integration.py` from Hostable with both Linux debug binaries built and Docker Compose available. The test creates a private network, sends a request through SecureWeb to a disposable HTTP service, restarts the gateway, then removes the route and checks the resulting 404.
