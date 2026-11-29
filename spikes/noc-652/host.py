#!/usr/bin/python3.12 -I
"""Minimal WebKitGTK 6.0 host for NOC-652.

Serves page/ on http://127.0.0.1:<port>, opens it in a WebKitWebView with
the chosen features enabled, prints every JSON report the page POSTs to
/report and quits on {"done": true}.

Usage: xvfb-run -a /usr/bin/python3.12 -I host.py [--features A,B,C]
       [--ephemeral] [--page index.html] [--timeout 30]
"""
import argparse, json, os, sys, tempfile, threading, http.server, functools
import gi
gi.require_version('Gtk', '4.0'); gi.require_version('WebKit', '6.0')
from gi.repository import Gtk, GLib, WebKit

ap = argparse.ArgumentParser()
ap.add_argument('--features', default='FileSystem,AccessHandle,StorageAPI')
ap.add_argument('--ephemeral', action='store_true')
ap.add_argument('--page', default='index.html')
ap.add_argument('--timeout', type=int, default=60)
ap.add_argument('--port', type=int, default=8652, help='fixed, so the origin and its storage stay the same across runs')
ap.add_argument('--data-dir', default=None)
ap.add_argument('--kill-after-report', action='store_true',
                help='SIGKILL the whole host (and its WebKit processes) on the first report')
args = ap.parse_args()
here = os.path.dirname(os.path.abspath(__file__))
loop = GLib.MainLoop()
result = {'webkit': f'{WebKit.get_major_version()}.{WebKit.get_minor_version()}.{WebKit.get_micro_version()}',
          'features': args.features, 'ephemeral': args.ephemeral, 'reports': []}

class Handler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
    def end_headers(self):
        self.send_header('Cache-Control', 'no-store')
        super().end_headers()
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get('Content-Length', 0)))
        self.send_response(204); self.end_headers()
        data = json.loads(body or b'{}')
        if data.get('done'):
            GLib.idle_add(loop.quit)
        else:
            result['reports'].append(data)
            if args.kill_after_report:
                print(json.dumps(result, indent=2), flush=True)
                os.killpg(0, 9)

srv = http.server.ThreadingHTTPServer(('127.0.0.1', args.port),
        functools.partial(Handler, directory=os.path.join(here, 'page')))
threading.Thread(target=srv.serve_forever, daemon=True).start()

os.setpgrp() if args.kill_after_report else None
Gtk.init()
if args.ephemeral:
    session = WebKit.NetworkSession.new_ephemeral()
else:
    d = args.data_dir or tempfile.mkdtemp(prefix='noc652-')
    session = WebKit.NetworkSession.new(os.path.join(d, 'data'), os.path.join(d, 'cache'))
    result['dataDir'] = d
settings = WebKit.Settings()
settings.set_enable_developer_extras(True)
wanted = [f for f in args.features.split(',') if f]
all_features = WebKit.Settings.get_all_features()
for i in range(all_features.get_length()):
    f = all_features.get(i)
    if f.get_identifier() in wanted:
        settings.set_feature_enabled(f, True)
result['enabled'] = [all_features.get(i).get_identifier() for i in range(all_features.get_length())
                     if settings.get_feature_enabled(all_features.get(i)) and all_features.get(i).get_identifier() in wanted]
view = WebKit.WebView(network_session=session, settings=settings)
win = Gtk.Window(); win.set_child(view); win.present()
view.load_uri(f'http://127.0.0.1:{srv.server_address[1]}/{args.page}')
def timeout():
    result['timeout'] = True; loop.quit()
GLib.timeout_add_seconds(args.timeout, timeout)
loop.run()
print(json.dumps(result, indent=2))
