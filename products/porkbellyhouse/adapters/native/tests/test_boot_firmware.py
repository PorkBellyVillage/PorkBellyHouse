"""Use the production flash pipeline against an in-memory bus and temporary firmware files."""
from pathlib import Path
import binascii
import json
import struct
import subprocess
import sys
import tempfile
import zipfile


def hexline(offset, kind, data):
    row=bytes([len(data),offset>>8,offset&255,kind])+data
    return ":"+(row+bytes([-sum(row)&255])).hex()


with tempfile.TemporaryDirectory() as temporary:
    root=Path(temporary)
    firmware=root/"firmwares/dongle"
    firmware.mkdir(parents=True)
    hexdata=("\n".join(hexline(0x1000+i,0,bytes(range(16))) for i in range(0,256,16))+"\n:00000001ff\n").encode()
    uf2=bytearray(512)
    struct.pack_into("<8I",uf2,0,0x0a324655,0x9e5d5157,0x2000,0x1000,256,0,1,0xada52840)
    struct.pack_into("<I",uf2,508,0x0ab16f30)
    for mode,data,board,variant in [("hex",hexdata,1,"holyiot"),("uf2",uf2,0,"nosd")]:
        path=root/("我的固件."+mode)
        path.write_bytes(data)
        with zipfile.ZipFile(firmware/(variant+".zip"),"w") as archive:
            archive.writestr("board.json",'{"firmware":"0x0042"}')
            archive.writestr("install."+mode,data)
        for source in ["package","file"]:
            scenarios=["ok","wrong-readback"]
            if source=="file": scenarios+=["file-changed"]
            if mode=="hex": scenarios+=["wrong-port","ambiguous"]
            else: scenarios+=["bad-layout"]+(["bad-image"] if source=="file" else [])
            for case in scenarios:
                body=bytes(512) if case=="bad-image" else data
                path.write_bytes(body)
                target=dict(parent="OHDG-A1B2C3D410203040",kind="host",board=board,firmware=34,latest=66,bank=0,soft=False,
                            route=mode,source=source,file=str(path),crc32=binascii.crc32(body)^int(case=="file-changed"),size=len(body))
                (root/"target.json").write_text(json.dumps(target),encoding="utf-8")
                subprocess.run([sys.argv[1],str(root),case],check=True)
