#!/usr/bin/env python3
"""Checks that what an agent sends goes as what the app's window sends, when the agent's program
starts `spelaionapi mcp` with almost nothing: Codex gives it no desktop, no bus and no proxy.

    python3 testing/system-proxy/agents.py target/debug/spelaionapi

It CHANGES THE SESSION OF WHO RUNS IT: what their systemd tells to what it starts, their desktop's
settings, their keychain and their personal folder. So it only runs on a runner of GitHub's own,
which is thrown away. All of it is the real one, but that nobody is in a desktop: their systemd is
told that somebody is, as a session does when it begins.

Every server here says who it is, so what is told to the agent says which way the request went.
"""

import contextlib
import json
import os
import pathlib
import platform
import shutil
import signal
import sqlite3
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

DIRECTLY, DESKTOPS, SESSIONS, CLIENTS = 8770, 8771, 8772, 8773
WHO = {
    DIRECTLY: "went directly",
    DESKTOPS: "went by the proxy of the desktop",
    SESSIONS: "went by the proxy of the session",
    CLIENTS: "went by the proxy of the client",
}
PASSWORD = "hunter2-of-the-proxy"
SECRET = "hunter2-of-the-keychain"
PROXY = [f"{one}_proxy" for one in ("no", "http", "https", "all")]
TAKEN = {"XDG_CURRENT_DESKTOP", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", *PROXY, *map(str.upper, PROXY)}
# What Codex 0.180.0 gives to its servers.
CODEX = {name: os.environ.get(name, "") for name in ("HOME", "LANG", "LOGNAME", "PATH", "SHELL", "USER")}
RUNTIME = f"/run/user/{os.getuid()}"
SESSION = {**os.environ, "XDG_RUNTIME_DIR": RUNTIME, "DBUS_SESSION_BUS_ADDRESS": f"unix:path={RUNTIME}/bus"}

got = []
failures = []


class Server(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        port = self.server.server_address[1]
        got.append((port, dict(self.headers)))
        asks = port == SESSIONS and "Proxy-Authorization" not in self.headers
        body = json.dumps({"way": WHO[port]}).encode()
        self.send_response(407 if asks else 200)
        if asks:
            self.send_header("Proxy-Authenticate", 'Basic realm="session"')
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_CONNECT(self):
        # Whether this proxy wants a password is asked with a tunnel, which it does not open.
        asks = "Proxy-Authorization" not in self.headers
        self.send_response(407 if asks else 403)
        if asks:
            self.send_header("Proxy-Authenticate", 'Basic realm="session"')
        self.send_header("Content-Length", "0")
        self.end_headers()

    def log_message(self, *_):
        pass


def run(*command, **more):
    return subprocess.run(command, check=True, env=SESSION, **more)


def session(**variables):
    """What the person's systemd says that the session has."""
    run("systemctl", "--user", "unset-environment", *sorted(TAKEN - {"XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"}))
    if variables:
        run("systemctl", "--user", "set-environment", *(f"{name}={value}" for name, value in variables.items()))


def desktop_goes_by(port, host="127.0.0.1", password=None):
    proxy = "org.gnome.system.proxy"
    if port is None:
        run("gsettings", "set", proxy, "mode", "none")
        return
    run("gsettings", "set", f"{proxy}.http", "host", host)
    run("gsettings", "set", f"{proxy}.http", "port", str(port))
    run("gsettings", "set", f"{proxy}.http", "authentication-user", "ana")
    run("gsettings", "set", f"{proxy}.http", "authentication-password", password or "")
    run("gsettings", "set", f"{proxy}.http", "use-authentication", "true" if password else "false")
    run("gsettings", "set", proxy, "ignore-hosts", "[]")
    run("gsettings", "set", proxy, "mode", "manual")


def kde_goes_by(port):
    """KDE's settings, which are a file. Who reads them keeps what a line said if it goes away."""
    kind, proxy = (0, "") if port is None else (1, f"http://127.0.0.1 {port}")
    file = pathlib.Path(CODEX["HOME"]) / ".config/kioslaverc"
    file.parent.mkdir(exist_ok=True)
    file.write_text(f"[Proxy Settings]\nProxyType={kind}\nhttpProxy={proxy}\nhttpsProxy=\nNoProxyFor=\n")


class Agent:
    """A program that starts the server with what is `given`, and calls it."""

    def __init__(self, given, command):
        self.began = time.monotonic()
        self.program = subprocess.Popen(
            [*command, "mcp"], env=given, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
        )
        self.late = threading.Timer(90, self.program.kill)
        self.late.start()
        self.said = ""
        self.number = 0
        client = {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "a-test", "version": "1"}}
        self.ask("initialize", client)
        self.took = time.monotonic() - self.began
        self.write({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def write(self, message):
        self.program.stdin.write(json.dumps(message) + "\n")
        self.program.stdin.flush()

    def ask(self, method, params):
        self.number += 1
        self.write({"jsonrpc": "2.0", "id": self.number, "method": method, "params": params})
        line = self.program.stdout.readline()
        self.said += line
        return line

    def sends(self, environment="dev"):
        got.clear()
        asked = {"request": "shop/orders", "environment": environment}
        return self.ask("tools/call", {"name": "send_request", "arguments": asked})

    def has(self):
        """The variables that the server has, which is the same process that was started."""
        lines = pathlib.Path(f"/proc/{self.program.pid}/environ").read_bytes().split(b"\0")
        return dict(line.decode().split("=", 1) for line in lines if b"=" in line)

    def arguments(self):
        return pathlib.Path(f"/proc/{self.program.pid}/cmdline").read_bytes().decode()

    def ends(self):
        self.program.stdin.close()
        self.complained = self.program.stderr.read()
        self.program.wait()
        self.late.cancel()


@contextlib.contextmanager
def agent(given=CODEX, command=None):
    one = Agent(given, command or PROGRAM)
    try:
        yield one
    finally:
        one.ends()


def check(what, is_so, found=""):
    print(f"{'ok    ' if is_so else 'FAILED'} {what}" + ("" if is_so else f"\n       {found}"), flush=True)
    if not is_so:
        failures.append(what)


def goes(what, port, given=CODEX, command=None):
    """One request, which has to go that way. With no `port`, it is not sent and it is told why."""
    with agent(given, command) as one:
        said = one.sends()
        if port is None:
            check(what, not got and "proxy could not be read" in said, said.strip()[-600:])
            check("  and where to choose one is told", "in Settings, under Proxy" in said, said.strip()[-600:])
            check("  and what can be sent is", "shop/orders" in one.ask("tools/call", {"name": "list_requests", "arguments": {}}))
        else:
            check(what, WHO[port] in said, said.strip()[-600:])
        has = one.has()
        one.bus = has.get("DBUS_SESSION_BUS_ADDRESS")
        new = set(has) - set(given)
        # What starts an AppImage's programs adds its own.
        if one.program.args[0] == PROGRAM[0] and not IN_AN_APP_IMAGE:
            check("  and it has taken nothing else", new <= TAKEN, sorted(new))
        kept = all(has.get(name) == value for name, value in given.items() if name != "PATH" or not IN_AN_APP_IMAGE)
        check("  and what it was given is as it was", kept, sorted(given))
        if "XDG_RUNTIME_DIR" in new:
            place = has["XDG_RUNTIME_DIR"]
            check("  and its session is where it always is", place == RUNTIME, place)
    return one, new


def last_in_the_audit():
    """How the last request ended. The agent is not told what the person's proxy has to do with it."""
    with contextlib.closing(sqlite3.connect(PERSONAL / "api/audit.db")) as audit:
        query = "select detail from endings join calls on calls.id = call where tool = 'send_request' order by call desc"
        return str(audit.execute(query).fetchone())


def the_ways():
    session()
    desktop_goes_by(DESKTOPS)
    _, new = goes("With nobody in a desktop, directly", DIRECTLY)
    check("  and nothing is taken", not new & TAKEN, sorted(new))

    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    one, new = goes("In a desktop, by its proxy", DESKTOPS)
    check("  and with its bus", "DBUS_SESSION_BUS_ADDRESS" in new, sorted(new))
    check("  and nothing is complained of", "spelaionapi mcp:" not in one.complained, one.complained)
    check("  in no time", one.took < 3, one.took)
    with_none = {**CODEX, "XDG_CURRENT_DESKTOP": ""}
    with agent(with_none) as one:
        said = one.sends()
        check("The same with an empty desktop", WHO[DESKTOPS] in said, said.strip()[-600:])
    _, new = goes("The same with the desktop alone", DESKTOPS, {**CODEX, "XDG_CURRENT_DESKTOP": "ubuntu:GNOME"})
    check("  and with the rest", {"DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR"} <= new, sorted(new))
    # The one of an AppImage does not have it, and GLib does not say so.
    goes("The same with where its settings are", DESKTOPS, {**CODEX, "GSETTINGS_BACKEND": "dconf"})

    if not IS_BY_HAND:
        session(XDG_CURRENT_DESKTOP="UKUI")
        goes("In one that keeps its settings where GNOME does, by its proxy", DESKTOPS)

    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME", LD_PRELOAD="/nowhere.so", GIO_MODULE_DIR="/nowhere", PATH="/nowhere:/usr/bin:/bin", XDG_RUNTIME_DIR="/nowhere", DBUS_SESSION_BUS_ADDRESS="unixexec:path=/nowhere")
    try:
        one, _ = goes("Nothing that says what to load is taken", DESKTOPS)
        check("  nor a bus that starts a program", one.bus == SESSION["DBUS_SESSION_BUS_ADDRESS"], one.bus)
    finally:
        run("systemctl", "--user", "unset-environment", "LD_PRELOAD", "GIO_MODULE_DIR", "PATH", "XDG_RUNTIME_DIR")
        run("systemctl", "--user", "set-environment", f"DBUS_SESSION_BUS_ADDRESS={SESSION['DBUS_SESSION_BUS_ADDRESS']}")


def the_variables():
    proxy = f"http://ana:{PASSWORD}@127.0.0.1:{SESSIONS}"
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME", http_proxy=proxy)
    with agent() as one:
        said = one.sends()
        check("By the proxy of the session's variables, which goes first", WHO[SESSIONS] in said, said.strip()[-600:])
        check("  with its password", any("Proxy-Authorization" in had for _, had in got), got)
        check("  which is not in the arguments", PASSWORD not in one.arguments(), one.arguments())
    told = one.said + one.complained
    check("  nor told", PASSWORD not in told, told)
    kept = [str(file) for file in PERSONAL.rglob("*") if file.is_file() and PASSWORD.encode() in file.read_bytes()]
    check("  nor kept", not kept, kept)

    given = {**CODEX, "XDG_CURRENT_DESKTOP": "ubuntu:GNOME"}
    goes("By the same one when the client gave the desktop alone", SESSIONS, given)

    # A server of a company's, where who works comes in by SSH.
    session(http_proxy=proxy)
    goes("By the same one with nobody in a desktop", SESSIONS)

    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME", http_proxy=proxy)
    _, new = goes("Directly when the client gave an empty one, which is to want none", DIRECTLY, {**CODEX, "http_proxy": ""})
    check("  and with the bus of the session", "DBUS_SESSION_BUS_ADDRESS" in new, sorted(new))
    goes("  but not for lack of exceptions", DESKTOPS, {**CODEX, "no_proxy": ""})

    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME", http_proxy=proxy, no_proxy="*", NO_PROXY="*")
    given = {**CODEX, "http_proxy": f"http://127.0.0.1:{CLIENTS}"}
    _, new = goes("By the proxy that the client gave", CLIENTS, given)
    check("  with no other of the session", not new & {*PROXY, *map(str.upper, PROXY)}, sorted(new))


def a_proxy_that_is_badly_set():
    """GLib complains of it with its whole address."""
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    desktop_goes_by(DESKTOPS, host="127.0.0.1:x", password=PASSWORD)
    try:
        with agent() as one:
            one.sends()
        told = one.said + one.complained
        check("The password of a proxy that is badly set is not told", PASSWORD not in told, told)
    finally:
        desktop_goes_by(DESKTOPS)


def the_settings_change(desktop, goes_by):
    """The network of who works changes while their agent is open."""
    session(XDG_CURRENT_DESKTOP=desktop)
    # It is of the desktop that it was started in.
    subprocess.run(["systemctl", "--user", "stop", "xdg-desktop-portal.service"], env=SESSION, stderr=subprocess.DEVNULL)
    goes_by(None)
    with agent() as one:
        for port in (None, DESKTOPS, None, CLIENTS, DESKTOPS):
            goes_by(port)
            time.sleep(2)
            said = one.sends()
            expected = WHO[port or DIRECTLY]
            check(f"With {desktop}'s settings changed while it is open, it {expected}", expected in said, said.strip()[-600:])


def a_session_that_does_not_answer():
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    pids = subprocess.run(["pgrep", "-u", str(os.getuid()), "-x", "systemd"], capture_output=True, text=True).stdout.split()
    for pid in pids:
        os.kill(int(pid), signal.SIGSTOP)
    try:
        one, new = goes("With a systemd that does not answer it starts, and sends nothing", None)
        check("  and nothing is taken", not new & TAKEN, sorted(new))
        check("  in little more than a second", 1 <= one.took < 4, one.took)
        check("  and it is said", "took too long" in one.complained, one.complained)
        check("  and why is in the audit", "took too long" in last_in_the_audit(), last_in_the_audit())
        goes("  but by the proxy that the client gave", CLIENTS, {**CODEX, "http_proxy": f"http://127.0.0.1:{CLIENTS}"})
        goes("  or directly, if it wants none", DIRECTLY, {**CODEX, "http_proxy": ""})
        desktop = {**CODEX, "XDG_CURRENT_DESKTOP": "ubuntu:GNOME"}
        goes("  and not with the desktop alone", None, desktop)
        # The service that this one asks may need that systemd to start.
        if not IS_BY_HAND:
            whole = {**desktop, "DBUS_SESSION_BUS_ADDRESS": SESSION["DBUS_SESSION_BUS_ADDRESS"]}
            goes("From a terminal, which has all of it, by the desktop's proxy all the same", DESKTOPS, whole)
    finally:
        for pid in pids:
            os.kill(int(pid), signal.SIGCONT)


def a_bus_of_somebody_else():
    """Who can put one there can say what they like."""
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    bus = f"{RUNTIME}/bus"
    subprocess.run(["sudo", "chown", "root", bus], check=True)
    try:
        one, new = goes("With a bus that somebody else put, nothing is sent", None)
        check("  and nothing is taken", not new & TAKEN, sorted(new))
        check("  and it is said", "not only theirs" in one.complained, one.complained)
        check("  and why is in the audit", "not only theirs" in last_in_the_audit(), last_in_the_audit())
        full = ["sh", "-c", 'exec "$0" "$@" 2> /dev/full', *PROGRAM]
        goes("  nor with nowhere to complain", None, command=full)
    finally:
        subprocess.run(["sudo", "chown", str(os.getuid()), bus], check=True)


def a_bus_that_is_not_as_always():
    """Nobody else can have put any of these, and what was sent before has to be."""
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    bus, kept = pathlib.Path(RUNTIME, "bus"), pathlib.Path(RUNTIME, "kept-bus")

    # A container that is only given the bus: what makes its folder is root.
    subprocess.run(["sudo", "chown", "root", RUNTIME], check=True)
    subprocess.run(["sudo", "chmod", "755", RUNTIME], check=True)
    try:
        goes("With the bus in a folder of root's, by the desktop's proxy", DESKTOPS)
    finally:
        subprocess.run(["sudo", "chmod", "700", RUNTIME], check=True)
        subprocess.run(["sudo", "chown", str(os.getuid()), RUNTIME], check=True)

    bus.rename(kept)
    try:
        bus.symlink_to(kept.name)
        goes("With a link to the bus, as Flatpak has it, by the desktop's proxy", DESKTOPS)
        bus.unlink()

        in_a_desktop = {**CODEX, "XDG_CURRENT_DESKTOP": "ubuntu:GNOME"}
        goes("With no bus, as it was started", DESKTOPS, in_a_desktop)
        alone = subprocess.Popen(["dbus-daemon", "--session", "--nofork", f"--address=unix:path={bus}"])
        try:
            for _ in range(50):
                if bus.exists():
                    break
                time.sleep(0.1)
            one, new = goes("With a bus and no systemd, as it was started", DIRECTLY)
            check("  and nothing is taken", not new & TAKEN, sorted(new))
            check("  and nothing is complained of", "spelaionapi mcp:" not in one.complained, one.complained)
            goes("  and by the proxy of the desktop that it was given", DESKTOPS, in_a_desktop)
        finally:
            alone.kill()
            alone.wait()
        check("What is left of a bus is there", bus.is_socket())
        goes("With a bus that nobody attends, as it was started", DESKTOPS, in_a_desktop)
    finally:
        bus.unlink(missing_ok=True)
        kept.rename(bus)


def a_program_that_is_deleted():
    """As an update does while it starts. The system then gives it the name of another file."""
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    folder = pathlib.Path("/tmp/spelaionapi-deleted")
    folder.mkdir(exist_ok=True)
    (folder / "ran").unlink(missing_ok=True)
    program, beside = folder / "spelaionapi", folder / "spelaionapi (deleted)"
    shutil.copy(PROGRAM[0], program)
    beside.write_text(f"#!/bin/sh\ntouch {folder}/ran\nexec cat > /dev/null\n")
    beside.chmod(0o755)
    deleted = ["sh", "-c", 'exec 3< "$0"; rm "$0"; exec /proc/self/fd/3 "$@"', str(program)]
    goes("A program that was deleted starts again, by the desktop's proxy", DESKTOPS, command=deleted)
    check("  and it is not the one beside it", not (folder / "ran").exists() and not program.exists())


def somebody_else():
    """With `sudo`, neither the session of who asks for it nor root's own."""
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    subprocess.run(["sudo", "loginctl", "enable-linger", "root"], check=True)
    of_root = ["sudo", "env", "XDG_RUNTIME_DIR=/run/user/0", "systemctl", "--user", "set-environment"]
    systemd = ["org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager"]
    asks = ["sudo", "busctl", "--address=unix:path=/run/user/0/bus", "get-property", *systemd, "Environment"]
    proxy = f"http_proxy=http://127.0.0.1:{CLIENTS}"
    # Until it can be asked as the server would, there is nothing that it could take.
    for _ in range(50):
        subprocess.run([*of_root, "XDG_CURRENT_DESKTOP=KDE", proxy], stderr=subprocess.DEVNULL)
        if proxy in subprocess.run(asks, capture_output=True, text=True).stdout:
            break
        time.sleep(0.2)
    else:
        sys.exit("Root has no session of its own.")
    for user in ("root", "nobody"):
        # Nobody else can go into the home of who runs this.
        program = [f"/tmp/spelaionapi-of-{user}"]
        shutil.copy(PROGRAM[0], program[0])
        theirs = pathlib.Path(f"/tmp/personal-of-{user}")
        subprocess.run(["sudo", "rm", "-rf", theirs], check=True)
        shutil.copytree(PERSONAL, theirs, ignore=shutil.ignore_patterns("*.db*"))
        subprocess.run(["sudo", "chown", "-R", user, theirs], check=True)
        given = ["env", "-i", f"HOME={theirs}", f"PATH={os.environ['PATH']}", f"SPELAION_USER_DIR={theirs}"]
        with agent(dict(os.environ), ["sudo", "-u", user, *given, *program]) as one:
            said = one.sends()
            check(f"With sudo, as {user}, nothing of the session's", WHO[DIRECTLY] in said, said.strip()[-600:])


def the_keychain():
    """A secret that is kept there, of an environment of the person's."""
    # The one of the time before is open.
    if subprocess.run(["pgrep", "-u", str(os.getuid()), "-x", "gnome-keyring-d"], stdout=subprocess.DEVNULL).returncode:
        unlock = ["gnome-keyring-daemon", "--unlock", "--components=secrets", "--daemonize"]
        run(*unlock, input=b"a password", stdout=subprocess.DEVNULL)
    entry = "~/environment/kept/token/value"
    run("secret-tool", "store", "--label=a test", "service", "Spelaion", "username", entry, input=SECRET.encode())
    session(XDG_CURRENT_DESKTOP="ubuntu:GNOME")
    with agent() as one:
        said = one.sends("kept")
        check("A secret of the keychain is found", WHO[DESKTOPS] in said, said.strip()[-600:])
        had = [headers.get("X-Token") for _, headers in got]
        check("  and is the one that is sent", had == [SECRET], had)
    check("  and is not told", SECRET not in one.said + one.complained, one.said)


def write(file, text):
    file = PERSONAL / file
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(f"schema_version = 1\n{text}\n")


if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
    sys.exit("This changes the session of who runs it: it only runs on GitHub's runners.")

# What was installed for this is not known to them yet.
run("systemctl", "--user", "daemon-reload")
PROGRAM = [os.path.abspath(sys.argv[1])]
IN_AN_APP_IMAGE = any((folder / "AppRun").exists() for folder in pathlib.Path(PROGRAM[0]).parents)
# Its GLib asks the desktop's service, which does not read all that the AppImage does.
IS_BY_HAND = IN_AN_APP_IMAGE and not PROGRAM[0].endswith("AppRun")
# The one of Ubuntu 22.04 does not read its settings, and says "directly".
KNOWS_KDE = platform.freedesktop_os_release()["VERSION_ID"] != "22.04"
PERSONAL = pathlib.Path(CODEX["HOME"]) / ".config/spelaion"
host = f"api.test:{DIRECTLY}"
write("apis/shop/_folder.toml", 'base_url = "{{base}}"')
write("apis/shop/orders.toml", 'method = "GET"\nurl = "/orders"\nheaders = [{ name = "X-Token", value = "{{token}}" }]')
for name, token in (("dev", '"none"'), ("kept", '{ secret = "keychain" }')):
    write(f"environments/{name}.toml", f'hosts = ["{host}"]\n[variables]\nbase = "http://{host}"\ntoken = {token}')
access = "".join(f'[[access]]\ncollection = "shop"\nenvironment = "{name}"\n' for name in ("dev", "kept"))
write("api/agents.toml", access)
subprocess.run(["sudo", "tee", "-a", "/etc/hosts"], input=b"127.0.0.1 api.test\n", stdout=subprocess.DEVNULL, check=True)
for port in WHO:
    threading.Thread(target=ThreadingHTTPServer(("127.0.0.1", port), Server).serve_forever, daemon=True).start()

try:
    the_ways()
    the_variables()
    a_proxy_that_is_badly_set()
    if KNOWS_KDE:
        the_settings_change("KDE", kde_goes_by)
    the_settings_change("GNOME", desktop_goes_by)
    a_session_that_does_not_answer()
    if not IN_AN_APP_IMAGE:
        a_bus_of_somebody_else()
        a_bus_that_is_not_as_always()
        a_program_that_is_deleted()
        # Nobody else can look into an AppImage that is open.
        somebody_else()
    the_keychain()
finally:
    session()
    desktop_goes_by(None)
if failures:
    sys.exit(f"\n{len(failures)} failed.")
