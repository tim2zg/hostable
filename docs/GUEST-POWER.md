# Limited guest power controls

Use this mode when the dashboard should manage power on specific guests while general Proxmox administration stays disabled. Hostable supports virtual machines and containers. Each Hostable administrator has the same access.

## Set the scope

1. Keep an audit-only baseline for the Proxmox user and its privilege-separated API token. Use the Proxmox permissions editor to add a role containing only `VM.PowerMgmt` on each selected `/vms/<id>` for both identities. Keep their existing audit rights effective at each guest path. Check effective permissions after applying the ACL. Avoid granting power at the root or on the entire guest collection.
2. Put the reviewed guest identities in the manager's private environment file. Each entry contains the VMID, node, guest type and exact inventory name. Set the manager's own VMID if it runs inside a guest.

```dotenv
HOSTABLE_PVE_READ_ONLY=true
HOSTABLE_POWER_GUESTS='[{"vmid":201,"node":"lab","type":"lxc","name":"web"},{"vmid":202,"node":"lab","type":"qemu","name":"desktop"}]'
HOSTABLE_MANAGER_VMID=209
```

3. Restart Hostable. Review **Settings** and check **Guests**. The **Limited power** label indicates that at least one inventory entry matches. A missing or invalid list grants no scoped controls. Setting the list also disables general Proxmox controls. The Proxmox ACL remains the authority for the token. No permission changes are made by the application.

## Use the controls

Open one guest. Review its name, node and ID before confirming **Start**. For **Shut down**, type the ID. The request asks Proxmox to shut the guest down gracefully with a 60-second timeout and force-stop disabled. A failed or interrupted request requires checking Proxmox task history before retrying. Hostable does not escalate to a force-stop.

The manager verifies the configured identity against the inventory and live state before submitting the request, rejects unexpected fields, and checks the Proxmox task result. A manager shutting down its own guest can report only submission. Templates, offline nodes, paused or locked guests, HA-managed guests and active deployment or rollback conflicts can block actions.

Shutting down the firewall, storage or manager can disconnect you or interrupt dependent guests. Have independent console access. There is no bulk power action. The token itself has the broader [Proxmox power privilege](https://github.com/proxmox/pve-docs/blob/master/pveum.adoc), including hard stops. Protect the manager and its backups accordingly.

## Remove access

Remove the power ACLs for the user and token before deleting, moving or reusing an ID. Remove the corresponding environment entries and restart Hostable. For audit-only use, keep `HOSTABLE_PVE_READ_ONLY=true` and remove the power list and power ACLs. Recheck effective privileges and Settings. A new guest reusing the same ID, type, node and name cannot be distinguished by this policy.
