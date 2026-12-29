"""Synthetic native input and real compositor screenshots in private namespaces."""
import json
import os
from pathlib import Path
import re
import socket
import subprocess
import time

from PIL import Image, ImageChops

host = os.environ | {"WAYLAND_DISPLAY": "bd-host"}
nested = os.environ | {"WAYLAND_DISPLAY": "bd-dragon-1"}
logs = Path(os.environ["LOGS"])
target = Path(os.environ["TARGET"])
comp = os.environ["COMPPID"]
assert Path(os.environ["WORK"]).name.startswith("bd-mp3diags-smoke.")
assert os.environ["BD_MP3DIAGS_TEST"] == "private"


def wait(check, label):
    for _ in range(100):
        try:
            result = check()
            if result:
                return result
        except (ValueError, OSError, KeyError):
            pass
        time.sleep(.1)
    raise RuntimeError(label)


def snapshot():
    for pid in Path(f"/proc/{comp}/task/{comp}/children").read_text().split():
        env = dict(x.split(b"=",1) for x in Path(f"/proc/{pid}/environ").read_bytes().split(b"\0") if b"=" in x)
        path, token = env.get(b"BD_CONTROL_SOCKET"), env.get(b"BD_CONTROL_TOKEN")
        if not path or not token:
            continue
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(1)
            s.connect(path)
            s.sendall((json.dumps({"version":1,"token":token.decode(),"action":{"kind":"snapshot"}})+"\n").encode())
            return json.loads(s.makefile("rb").readline())
    return None


def capture(name):
    path=logs/(name+".png")
    subprocess.run([target/"debug/examples/appearance-capture",path],env=nested,check=True,timeout=5)
    return path


def command(name,*args):
    subprocess.run([target/"debug/examples/overview-input",name,*map(str,args)],env=host,check=True,timeout=4)
    time.sleep(.25)


def input_click(x,y):
    command("click",x,y)


state=wait(lambda: (s if (s:=snapshot()) and len(s.get("windows",[]))==1 else None),"MP3 Diags window mapped")
assert state["windows"][0].get("geometry")
time.sleep(1)
first=capture("paused")
# Query only the synthetic nested compositor window in the private KWin.
query=subprocess.Popen(["busctl","--address",os.environ["DBUS_SESSION_BUS_ADDRESS"],"call","org.kde.KWin","/KWin","org.kde.KWin","queryWindowInfo"],stdout=subprocess.PIPE)
time.sleep(.3)
input_click(720,450)
info=query.communicate(timeout=3)[0].decode()
assert '"caption" s "Baby Dragon nested compositor"' in info
g={k:float(re.search(rf'"{k}" d (-?[0-9.]+)',info)[1]) for k in ("x","y","width","height")}
assert g["width"]==state["output_width"]
offset=(g["x"],g["y"]+g["height"]-state["output_height"])
geom=state["windows"][0]["geometry"]
# The standard client header must reserve all four trailing icon positions.
# Check actual non-background pixels, not merely successful window mapping.
header=Image.open(first).convert("RGB")
for name,inset in [("menu",129),("minimize",95),("maximize",61),("close",27)]:
    x=geom["x"]+geom["width"]-inset
    y=geom["y"]+21
    glyph=header.crop((x-9,y-9,x+10,y+10))
    background=header.getpixel((x-10,y-10))
    assert sum(max(abs(a-b) for a,b in zip(p,background))>24 for p in (glyph.getpixel((i, j)) for i in range(glyph.width) for j in range(glyph.height))) >= 8, f"{name} icon clipped"
print("PASS menu, minimize, maximize and close all visible in the standard header")
# Open the menu, dismiss on the list, and select a flagged file.
def click_app(x,y):
    input_click(offset[0]+geom["x"]+x,offset[1]+geom["y"]+y)
click_app(geom["width"]-129,21)
opened=capture("options")
click_app(geom["width"]-400,400)
dismissed=capture("dismissed")
crop=(geom["x"]+geom["width"]-370,geom["y"]+48,geom["x"]+geom["width"]-112,geom["y"]+220)
def pixels(path):
    return Image.open(path).convert("RGB").crop(crop)
assert ImageChops.difference(pixels(first),pixels(opened)).getbbox(),"Options menu did not open"
assert not ImageChops.difference(pixels(first),pixels(dismissed)).getbbox(),"Options menu did not dismiss"
# First row sorts by issue severity; the inspector now appears only upon selection.
click_app(280,87)
selected=capture("selected")
assert ImageChops.difference(Image.open(first).convert("RGB"),Image.open(selected).convert("RGB")).getbbox(),"No selection changes"
# Preview visible fixable rows, never Apply.
click_app(geom["width"]-129,21)
click_app(geom["width"]-220,88)
preview=capture("preview")
assert ImageChops.difference(Image.open(selected).convert("RGB"),Image.open(preview).convert("RGB")).getbbox(),"No preview changes"
# Closing selected-file details also abandons the pending repair review.
click_app(geom["width"]-31,geom["height"]-212)
closed=capture("closed")
inspector=(geom["x"],geom["y"]+geom["height"]-235,geom["x"]+geom["width"],geom["y"]+geom["height"]-28)
def panel(path):
    return Image.open(path).convert("RGB").crop(inspector)
assert not ImageChops.difference(panel(first),panel(closed)).getbbox(),"Inspector did not close"
album=Path(os.environ["WORK"])/"Demo Album"
assert len(list(album.glob("*.mp3")))==5
assert not list(album.glob("*.bak")),"Read-only preview wrote a backup"
print("PASS private collection window, menu open/dismiss, selected-file inspector and repair preview")
