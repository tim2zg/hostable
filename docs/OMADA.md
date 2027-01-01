# In-place Omada controller updates

Use **Applications and updates → Update Omada** on a managed Alpine controller. The card probes the live controller and [TP-Link Linux x64 catalog](https://support.omadanetworks.com/en/download/software/omada-controller/). It offers a single update action when a newer compatible release exists. The user action immediately starts a maintenance job.

## Configure once

This helper supports an Alpine Hostable manager and an unprivileged Omada LXC on the same Proxmox node. Use the Alpine Omada template from the **Container recipes** wizard. It must have a managed, writable `mp0` at `/var/lib/omada` with backup inclusion enabled. The manager needs Proxmox rights for guest backup, power, snapshots and rollback. Ensure Proxmox has a backup destination and snapshot-capable storage for both disks.

Back up your controller, review `scripts/enable-omada.sh`, `scripts/omada-node.py` and `scripts/omada-start.sh` and run the following once as root on that node, replacing the arguments. Use the node address as seen from the manager.

```sh
bash scripts/enable-omada.sh MANAGER_ID OMADA_ID NODE_IP
```

For the original Alpine template, setup also installs the corrected launcher. It adds missing defaults, restarts the controller and verifies sustained HTTPS readiness. Schedule a brief interruption. Custom launchers are left untouched and setup stops for review.

Setup generates a dedicated SSH key in the manager under `/etc/hostable/omada/OMADA_ID`, pins the node host key, and installs the Python helper in `/usr/local/lib` on the node. It adds a [restricted forced command](https://man.openbsd.org/sshd.8) to root’s authorized keys. That file may be shared across the cluster. The command accepts only fixed maintenance operations for one specific guest and its recorded Hostable deployment marker. It does not accept arbitrary commands or download URLs. To revoke, remove just the corresponding restricted public key entry identified by its guest ID. Protect manager backups and reconfigure access after changing the node or replacing a guest.

## Operation and recovery

Choose backup storage if several destinations exist. Hostable remembers the selection after a successful update. Ensure at least 1.5 GiB is free on the controller root disk. The node needs outbound HTTPS to the release catalog and the guest needs HTTPS to the vendor download host.

The job stages the application, runs a stop-mode Proxmox backup, waits for Omada, stops the service cleanly, snapshots both disks, replaces the application and checks the HTTPS API for the exact target version. The guest ID, network settings and managed data volume stay in place. Reserve the controller's address if using DHCP. Expect a management interruption.

If activation or health verification fails, Hostable attempts to restore the snapshot, then restarts and checks the original controller. Keep independent controller exports. Review retained snapshots and backups for disk usage. Inspect any interrupted recovery in **Operation history** before taking further action.

Only newer releases in the same major and minor series are eligible. Changes of release series may require migration steps. Java, Alpine and MongoDB updates remain separate. Downloads are restricted to HTTPS links on TP-Link's official host with the expected filename, package layout and embedded version. The baseline archive has a pinned digest. Future unpinned releases rely on the vendor HTTPS connection. Their recorded hashes are for auditing.

The release checks run through `scripts/omada-node.py`. The browser fixture is `tests/omada-update-ui.mjs`. The disposable Alpine exercise in `tests/omada-guest.py` tests a 6.4 reinstall and the real 6.3.0.111 to 6.3.0.112 update. The manager test in `tests/omada-rollout.py` simulates a newer version, Proxmox tasks and a failed version check.
