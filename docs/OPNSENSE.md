# Connect an OPNsense firewall

Hostable can monitor one existing firewall. Open **OPNsense** in your authenticated Hostable dashboard over trusted HTTPS. No shell access or service restart is needed.

## Set up the connection

1. Use the OPNsense user manager to create a dedicated API account. Grant the dashboard diagnostics, gateway status and firmware privileges you actually need. Current [OPNsense ACLs](https://github.com/opnsense/core/blob/master/src/opnsense/mvc/app/models/OPNsense/Core/ACL/ACL.xml) group these under **Lobby: Dashboard**, **System: Gateways** and **System: Firmware**. These groups can grant additional actions. Restrict management network access to trusted clients.
2. Generate an API key and store the one-time [credential download](https://docs.opnsense.org/development/how-tos/api.html) privately. A separate API account lets you revoke the key independently.
3. Enter the firewall URL, such as `https://firewall.lan:8443`. Use a private IPv4 address (RFC 1918), a unique local IPv6 address or a hostname that resolves only to those addresses from the manager. The certificate must match. Leave out paths like `/api`.
4. Choose **Import key file** or enter the key and secret manually. The browser extracts the two values locally. For a private issuer, add one verified public CA certificate in PEM format under **Private CA certificate**. Keep private keys on the firewall.
5. Leave **Allow firmware installation** off for monitoring. Choose **Test connection**. Hostable sends the credentials to the manager over HTTPS and checks the firewall with read-only requests. Check the returned identity and any missing permissions. A test does not save the credentials.
6. Choose **Save connection**. Hostable verifies access again and loads the new settings immediately. Use **Replace connection** to rotate keys or change policy. Supply the credentials and optional CA again. A failed verification leaves the previous settings intact.

The manager stores the connection, including the key and secret, in `HOSTABLE_DATA_DIR/opnsense.json` with permissions `0600`. The browser cannot retrieve the saved credentials. Protect this file and manager backups. Proxmox read-only access and OPNsense permissions are independent.

## Optional command-line setup

For unattended installations, run the helper as the service account or root. Use the manager's actual data directory. The command prompts for both API values without echoing them.

```sh
python3 scripts/connect-opnsense.py --data-dir /etc/hostable --url https://firewall.example.org
```

Add `--ca-cert /etc/hostable/firewall-ca.pem` for a private CA. You can use `--credentials /secure/path/to/key-file` to read the downloaded file directly. Keep that file private. A credential downloaded to another machine can stay there if you use the interactive prompts.

The helper stores the CA path in the same configuration file. Keep the certificate at that location. Use `--replace` to rotate credentials or change policy, supplying all connection options again. Restart the manager after command-line changes.

## Monitor and update

- **OPNsense** in the sidebar displays system uptime, load averages, memory use, firmware and monitored gateways. A summary also appears on **Dashboard**. If the appliance denies a diagnostic request, the other available readings still appear.
- **Updates → OPNsense** shows the last reported firmware status. **Check OPNsense for updates** starts a fresh firmware probe. The separate automatic update policy applies only to Hostable.
- Firmware installation starts disabled. Select **Allow firmware installation** (or use `--enable-updates` in the helper) to permit authenticated Hostable administrators to request standard updates. This flag controls Hostable. The API account's own privileges still govern direct access to OPNsense.
- Review the packages and reboot indication. Back up the firewall configuration and arrange independent console access. During your maintenance window, choose **Review installation**, type `UPDATE` and choose **Install firmware**. A network outage can interrupt this page. Hostable submits the update once and polls the remote operation. Verify the result on OPNsense and run a new check after it reconnects.
- A review is valid for ten minutes, is replaced by a new check, and is lost on manager restart. Package or reboot changes invalidate it. A major upgrade must be handled in the native firmware UI. If status is uncertain after an interruption, inspect OPNsense before requesting another install.

## Explore the network

Once connected, open the tabs on the OPNsense page. Each tab loads on demand. The five network views use read-only GET requests, cap results at 500 items per view and return selected fields. Some OPNsense privileges also permit changes outside Hostable. Grant only the ones you need for the account.

| View | OPNsense permission | Scope |
| --- | --- | --- |
| Interfaces | Status → Interfaces | Addresses and interface statistics |
| Devices | Diagnostics → ARP Table | IPv4 neighbors recently seen by the firewall. This is not a complete inventory of connected clients. |
| Rules | Firewall → Rules | Rules exposed through the filter API. Rules managed elsewhere may be absent. |
| Aliases | Firewall → Aliases | Alias metadata without the address lists |
| Services | Status → Services | Service status |

A denied request on one tab leaves the other views available. Check the [OPNsense API reference](https://docs.opnsense.org/development/api.html) for the installed release. Changes to rules, aliases, interfaces and services remain in the firewall's own admin UI.

## API and tests

Every endpoint requires the same Hostable bearer token as the other administrator views. Only setup accepts a new address. The manager restricts UI destinations to the private network and fixes the upstream API paths. The client verifies TLS, refuses redirects, and returns selected fields instead of the raw firmware log.

| Hostable endpoint | Purpose |
| --- | --- |
| `POST /api/opnsense/connection/test` | Validate a connection and return available readings without saving |
| `POST /api/opnsense/connection` | Verify and save a new or replacement connection |
| `GET /api/opnsense/network/{view}` | Read interfaces, clients, rules, aliases or services |
| `GET /api/opnsense/dashboard` | Current diagnostics and gateway readings |
| `GET /api/opnsense/firmware` | Cached package status or active operation phase |
| `POST /api/opnsense/firmware/check` | Synchronous [firmware status probe](https://github.com/opnsense/core/blob/master/src/opnsense/mvc/app/controllers/OPNsense/Core/Api/FirmwareController.php) |
| `POST /api/opnsense/firmware/install` | Recheck the one-use review, then submit a standard update on explicit confirmation |

The browser fixtures in `tests/opnsense-ui.mjs` and `tests/opnsense-setup-ui.mjs` use Playwright and simulated API responses. The integration test `python3 tests/opnsense-api.py /path/to/hostable` starts the real manager with a disposable database and a local HTTPS server, using generated certificates and temporary credentials.
