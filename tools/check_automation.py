"""Exercise the installed application's two local automation transports."""
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import zlib

exe = Path(sys.argv[1]).resolve()
product = exe.stem.lower()
is_video = product == 'shrink'
route = '/v1/compressions' if is_video else '/v1/cutouts'
tool = 'shrink_compress' if is_video else 'cutout_remove_background'

def image_fixture(path):
    def chunk(key, data):
        return struct.pack('>I',len(data))+key+data+struct.pack('>I',zlib.crc32(key+data))
    rows = bytearray()
    for y in range(192):
        rows.append(0)
        for x in range(192):
            rows.extend((160,40,20) if (x-96)**2+(y-96)**2 < 55**2 else (235,235,235))
    path.write_bytes(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',192,192,8,2,0,0,0))+
                     chunk(b'IDAT',zlib.compress(rows))+chunk(b'IEND',b''))

def wait(job, lookup):
    started=time.monotonic()
    deadline=started+(240 if is_video else 900)
    while job['state'] in ('running','cancelling') and time.monotonic()<deadline:
        time.sleep(.2)
        job=lookup(job['id'])
    assert job['state']=='completed',job
    path=Path(job['result']['path'])
    assert path.is_file() and path.stat().st_size==job['result']['outputBytes']
    assert path.parent.samefile(work)
    if is_video:
        assert path.read_bytes()[4:8]==b'ftyp'
    else:
        assert path.read_bytes()[:8]==b'\x89PNG\r\n\x1a\n'
    print('Verified export in',round(time.monotonic()-started,1),'seconds',flush=True)
    return path

def start(mode):
    return subprocess.Popen([exe,mode,'--root',work],stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                            text=True,encoding='utf-8',env=dict(os.environ,CUTOUT_ORT_THREADS='2'))

def finish(proc):
    proc.stdin.close()
    try: assert proc.wait(timeout=30)==0
    finally:
        if proc.poll() is None: proc.kill(); proc.wait()

with tempfile.TemporaryDirectory() as scratch:
    work=Path(scratch)/'Test media'
    work.mkdir()
    source=work/('Camera clip.mov' if is_video else 'Studio photo.png')
    if is_video: shutil.copyfile(sys.argv[2],source)
    else: image_fixture(source)
    original=source.read_bytes()
    request={'input':source.name}
    proc=start('--api')
    try:
        ready=json.loads(proc.stdout.readline())
        assert ready['url'].startswith('http://127.0.0.1:')
        def http(path, body=None, token=ready['token'],method=None):
            req=urllib.request.Request(ready['url']+path,method=method,data=json.dumps(body).encode() if body is not None else None,
                headers={'Authorization':'Bearer '+token,'Content-Type':'application/json'})
            with urllib.request.urlopen(req,timeout=10) as response: return json.load(response)
        for body,token,status in [(request,'invalid',401),({'input':str(exe)},ready['token'],400)]:
            try: http(route,body,token); raise AssertionError('Invalid request accepted')
            except urllib.error.HTTPError as err: assert err.code==status
        a=wait(http(route,request),lambda job:http('/v1/jobs/'+job))
    finally: finish(proc)
    proc=start('--mcp')
    try:
        seq=0
        def rpc(method,params=None,notify=False):
            global seq
            seq+=1
            msg={'jsonrpc':'2.0','method':method}
            if not notify: msg['id']=seq
            if params is not None: msg['params']=params
            proc.stdin.write(json.dumps(msg)+'\n'); proc.stdin.flush()
            if not notify:
                while True:
                    response=json.loads(proc.stdout.readline())
                    if response.get('id')==seq: break
                assert 'error' not in response,response
                return response['result']
        hello=rpc('initialize',{'protocolVersion':'2025-11-25','capabilities':{},'clientInfo':{'name':'release-check','version':'1'}})
        assert 'tools' in hello['capabilities']
        rpc('notifications/initialized',notify=True)
        assert {t['name'] for t in rpc('tools/list')['tools']}=={tool,product+'_job_status',product+'_cancel_job'}
        def call(name,args):
            response=rpc('tools/call',{'name':name,'arguments':args})
            assert not response.get('isError'),response
            return json.loads(response['content'][0]['text'])
        b=wait(call(tool, request), lambda job:call(product+'_job_status',{'id':job}))
        assert a!=b
        if not is_video: assert a.read_bytes()==b.read_bytes()
        assert source.read_bytes()==original
    finally: finish(proc)
print(product,'passed HTTP authentication, folder scope, MCP discovery and both file exports.')
