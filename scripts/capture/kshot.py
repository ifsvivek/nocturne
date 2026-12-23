# kshot.py OUT.png : full frame of the private kwin on this D-Bus session (needs KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1 in that kwin only)
import os,sys,struct,threading
import gi
from gi.repository import Gio,GLib
from PIL import Image
r,w=os.pipe(); buf=[]
t=threading.Thread(target=lambda:[buf.append(b) for b in iter(lambda:os.read(r,1<<20),b'')]); t.start()
bus=Gio.bus_get_sync(Gio.BusType.SESSION); fds=Gio.UnixFDList.new(); i=fds.append(w)
res,_=bus.call_with_unix_fd_list_sync('org.kde.KWin','/org/kde/KWin/ScreenShot2','org.kde.KWin.ScreenShot2','CaptureWorkspace',GLib.Variant('(a{sv}h)',({},i)),None,0,8000,fds,None)
fds=None; os.close(w); import gc; gc.collect(); t.join(5)
m=res.unpack()[0]; d=b''.join(buf); print(m,len(d))
Image.frombuffer('RGBA',(m['width'],m['height']),d,'raw','RGBA',m['stride'],1).convert('RGB').save(sys.argv[1])
os._exit(0)
