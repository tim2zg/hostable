"""Exercise the real packaged manager with a disposable Proxmox API and fixed SSH responses."""
import json
import os
from pathlib import Path
import tempfile
import unittest
from test_api import API, Proxmox


class Omada(API):
    @classmethod
    def setUpClass(cls):
        cls.fixture = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.fixture.cleanup)
        cls.tools = Path(cls.fixture.name)
        ssh = cls.tools / 'ssh'
        ssh.write_text("""#!/usr/bin/env python3
import json,sys,time
from pathlib import Path
root=Path(__file__).parent
kind,vmid,owner,action,target=sys.argv[-1].split()
assert (kind,vmid,owner)==('omada-v1','301','task_fixture_301')
with (root/'actions').open('a') as log: print(action,file=log)
result={'ok':True}
if action=='inspect':result.update(current='6.4.0.53',newest='6.4.0.54',target='6.4.0.54')
if action=='stage':time.sleep(.6)
if action=='verify':result['current']='6.4.0.53' if (root/'fail').exists() else target
print(json.dumps(result))
""")
        ssh.chmod(0o700)
        previous = os.environ['PATH']
        os.environ['PATH'] = str(cls.tools)+os.pathsep+previous
        try:
            super().setUpClass()
        finally:
            os.environ['PATH'] = previous
        folder=Path(cls.temp.name,'data','omada','301')
        folder.mkdir(parents=True)
        (folder/'node').write_text('beta')
        (folder/'address').write_text('127.0.0.1')

    def test_one_click(self):
        self.seeded_workload()
        path=Path(self.temp.name,'data','secrets','deploy_task_fixture_301.json')
        p=json.loads(path.read_text())
        p.update(image='',env_vars={},app_port=8043,
                 ostemplate='templates:vztmpl/alpine-3.23-omada_6.4.0.53_amd64.tar.xz')
        p['mountpoints'][0]['container']='/var/lib/omada'
        path.write_text(json.dumps(p))
        cfg=Proxmox.guests[301]['config']
        cfg['mp0']='disk:subvol-301-disk-1,mp=/var/lib/omada,backup=1'
        original=cfg.copy()
        api='/workloads/fixture_workload/omada'
        choice={'version':'6.4.0.54','backup_storage':'archive'}
        self.assertEqual(self.request(api,'POST',choice,auth=False)[0],401)
        self.assertEqual(self.request('/workloads')[1][0]['omada'],True)
        code,data=self.request(api)
        self.assertEqual(code,200,data)
        self.assertEqual(data['pools'],['archive'])
        self.assertEqual(self.request(api,'POST',dict(choice,version='6.4.0.55'))[0],400)
        self.assertEqual(self.request(api,'POST',dict(choice,backup_storage='disk'))[0],400)
        cfg['mp0']=cfg['mp0'].replace('backup=1','backup=0')
        self.assertEqual(self.request(api,'POST',choice)[0],400)
        cfg.update(original)
        self.assertFalse(any(m=='POST' for m,path in Proxmox.calls))

        for failure in (False,True):
            if failure:
                (self.tools/'fail').touch()
            before=len(Proxmox.calls)
            code,result=self.request(api,'POST',choice)
            self.assertEqual(code,202,result)
            self.assertEqual(self.request(api,'POST',choice)[0],409)
            job=self.wait_job(result['task_id'])
            self.assertEqual(job['status'],'failed' if failure else 'succeeded',job)
            calls=[p for method,p in Proxmox.calls[before:] if method=='POST']
            self.assertTrue(calls[0].endswith('/vzdump'),calls)
            self.assertTrue(calls[1].endswith('/snapshot'),calls)
            self.assertEqual(any(p.endswith('/rollback') for p in calls),failure)
            self.assertFalse(any('/move_volume' in p or p.endswith('/lxc') for p in calls))
            self.assertEqual(Proxmox.guests[301]['config'],original)
            self.assertEqual(Proxmox.guests[301]['status'],'running')
            w=self.request('/workloads')[1][0]
            self.assertEqual(w['active']['vmid'],301)
            self.assertEqual(w['update']['backup_storage'],'archive')
            self.assertEqual(w['status'],'ready')
            self.assertIsNone(w['operation'])
        actions=(self.tools/'actions').read_text().splitlines()
        self.assertEqual([a for a in actions if a!='inspect'],
            ['stage','pause','activate','verify']*2+['resume'])
        print('PASS: real manager, one job, duplicate blocked, same CT and mount, automatic snapshot rollback on version mismatch')


if __name__ == '__main__':
    unittest.main(defaultTest='Omada.test_one_click')
