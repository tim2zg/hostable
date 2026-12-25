# Connect an OPNsense firewall

Hostable can monitor one existing appliance over HTTPS. The manager reads a single administrator-controlled connection at startup. The browser never needs the firewall API secret. Nothing is polled or installed on a firewall until you configure this connection.

## Set up the connection

1. Use the OPNsense user manager to create a dedicated API account. Grant the dashboard diagnostics, gateway status and firmware privileges you actually need. Current [OPNsense ACLs](https://github.com/opnsense/core/blob/master/src/opnsense/mvc/app/models/OPNsense/Core/ACL/ACL.xml) group these under **Lobby: Dashboard**, **System: Gateways** and **System: Firmware**. These groups can grant additional actions. Restrict management network access to trusted clients.
2. Generate an API key and store the one-time [credential download](https://docs.opnsense.org/development/how-tos/api.html) privately. A separate API account lets you revoke the key independently.
3. Use an HTTPS origin reachable by the manager. The certificate must match the hostname or IP you use. For an internal issuer, install its verified public CA certificate on the manager in a permanent location. Keep private keys on the firewall.
4. Run the following on the manager as the service account or root. Use the manager's actual data directory. The command prompts for both API values without echoing them.

```sh
python3 scripts/connect-opnsense.py --data-dir /etc/hostable --url https://firewall.example.org
```

Add `--ca-cert /etc/hostable/firewall-ca.pem` for a private CA. You can use `--credentials /secure/path/to/key-file` to read the downloaded file directly. Keep that file private. A credential downloaded to another machine can stay there if you use the interactive prompts.

The helper writes `opnsense.json` with mode 0600 in `HOSTABLE_DATA_DIR`. The file contains the URL, API key and secret, optional CA path and a boolean installation flag. Protect manager backups accordingly. Use `--replace` to rotate credentials or change policy, supplying all connection options again. Restart the manager after changes.

## Monitor and update

- **OPNsense** in the sidebar displays system uptime, load averages, memory use, firmware and monitored gateways. A summary also appears on **Dashboard**. If the appliance denies a diagnostic request, the other available readings still appear.
- **Settings → Portal updates → OPNsense firmware** shows the last reported firmware status. **Check OPNsense for updates** starts a fresh firmware probe. The separate automatic update policy applies only to Hostable.
- Firmware installation starts disabled. Add `--enable-updates` when configuring the connection to permit authenticated Hostable administrators to request standard updates. This flag controls Hostable. The API account's own privileges still govern direct access to OPNsense.
- Review the packages and reboot indication. Back up the firewall configuration and arrange independent console access. During your maintenance window, choose **Review installation**, type `UPDATE` and choose **Install firmware**. A network outage can interrupt this page. Hostable submits the update once and polls the remote operation. Verify the result on OPNsense and run a new check after it reconnects.
- A review is valid for ten minutes, is replaced by a new check, and is lost on manager restart. Package or reboot changes invalidate it. A major upgrade must be handled in the native firmware UI. If status is uncertain after an interruption, inspect OPNsense before requesting another install.

## API and tests

Every endpoint requires the same Hostable bearer token as the other administrator views. Destinations and upstream routes are fixed server-side. The client verifies TLS, refuses redirects, and returns selected fields instead of the raw firmware log.

| Hostable endpoint | Purpose |
| --- | --- |
| `GET /api/opnsense/dashboard` | Current diagnostics and gateway readings |
| `GET /api/opnsense/firmware` | Cached package status or active operation phase |
| `POST /api/opnsense/firmware/check` | Synchronous [firmware status probe](https://github.com/opnsense/core/blob/master/src/opnsense/mvc/app/controllers/OPNsense/Core/Api/FirmwareController.php) |
| `POST /api/opnsense/firmware/install` | Recheck the one-use review, then submit a standard update on explicit confirmation |

The browser fixture in `tests/opnsense-ui.mjs` uses Playwright and simulated API responses. The integration test `python3 tests/opnsense-api.py /path/to/hostable` starts the real manager with a disposable database and a local HTTPS server, using generated certificates and temporary credentials.
