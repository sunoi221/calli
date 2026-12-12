#!/usr/bin/env python3
"""Fake `org.pipewire.Telephony` D-Bus service for testing calli without a phone.

Requires python-dbus and PyGObject. Run inside a session bus, for example:

    dbus-run-session -- bash -c '
      python3 scripts/fake-telephony.py &
      ./target/debug/phoned --backend hfp &
      ./target/debug/calli status
    '

Environment:
    CALLI_FAKE_INCOMING_SECONDS  create one incoming call after N seconds (0 = off)
    CALLI_FAKE_OFONO_COMPAT      return oFono-style arrays instead of PipeWire
                                 dictionaries (1 = on)
    CALLI_FAKE_ACTIVATE_RETRIES  reject Activate with InvalidState N times
                                 before accepting it (0 = off)

This is a development tool, not part of the shipped daemon.
"""
import os
import dbus
import dbus.service
import dbus.mainloop.glib
from gi.repository import GLib

AG_PATH = "/org/pipewire/Telephony/ag0"
SESSION_PATH = "/org/pipewire/Telephony"
AG_ADDRESS = "AA:BB:CC:DD:EE:FF"
AG_IFACE = "org.pipewire.Telephony.AudioGateway1"
TRANSPORT_IFACE = "org.pipewire.Telephony.AudioGatewayTransport1"

# PipeWire returns a{oa{sv}}; oFono returns a(oa{sv}).
OFONO_COMPAT = os.environ.get("CALLI_FAKE_OFONO_COMPAT", "0") == "1"
MODEMS_OUT = "a(oa{sv})" if OFONO_COMPAT else "a{oa{sv}}"
CALLS_OUT = "a(oa{sv})" if OFONO_COMPAT else "a{oa{sv}}"


def as_objects(pairs):
    """Return the object list in the encoding used by the selected service."""
    return pairs if OFONO_COMPAT else dict(pairs)

dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
bus_name = dbus.service.BusName("org.pipewire.Telephony", bus)

state = {
    "calls": {},
    "next": 0,
    "audio": False,
    "activate_failures": int(os.environ.get("CALLI_FAKE_ACTIVATE_RETRIES", "0")),
}
call_objects = {}


def transport_state():
    return "active" if state["audio"] else "idle"


class Manager(dbus.service.Object):
    @dbus.service.method("org.ofono.Manager", in_signature="", out_signature=MODEMS_OUT)
    def GetModems(self):
        # PipeWire's oFono-compatible reply has empty properties; oFono
        # includes them. This mirrors the real services.
        properties = {} if not OFONO_COMPAT else {
            "Name": dbus.String("Fake Phone"),
            "Address": dbus.String(AG_ADDRESS),
        }
        return as_objects([(dbus.ObjectPath(AG_PATH), properties)])


class Call(dbus.service.Object):
    def __init__(self, path):
        super().__init__(bus, path)
        self.path = path

    @dbus.service.method("org.ofono.VoiceCall", in_signature="", out_signature="")
    def Answer(self):
        call = state["calls"].get(self.path)
        if not call:
            raise dbus.exceptions.DBusException(
                "InvalidState", name="org.pipewire.Telephony.Error.InvalidState"
            )
        call["state"] = "active"
        print("fake: answered", self.path, flush=True)

    @dbus.service.method("org.ofono.VoiceCall", in_signature="", out_signature="")
    def Hangup(self):
        if self.path not in state["calls"]:
            raise dbus.exceptions.DBusException(
                "InvalidState", name="org.pipewire.Telephony.Error.InvalidState"
            )
        print("fake: hung up", self.path, flush=True)
        remove_call(self.path)

    @dbus.service.method("org.ofono.VoiceCall", in_signature="", out_signature="a{sv}")
    def GetProperties(self):
        call = state["calls"].get(self.path, {})
        return {
            "State": dbus.String(call.get("state", "disconnected")),
            "LineIdentification": dbus.String(call.get("number", "")),
        }


class AudioGateway(dbus.service.Object):
    @dbus.service.method(
        "org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v"
    )
    def Get(self, interface, name):
        if interface == AG_IFACE and name == "Address":
            return dbus.String(AG_ADDRESS, variant_level=1)
        if interface == TRANSPORT_IFACE:
            if name == "Codec":
                return dbus.Byte(2, variant_level=1)
            if name == "State":
                return dbus.String(transport_state(), variant_level=1)
            if name == "RejectSCO":
                return dbus.Boolean(False, variant_level=1)
        raise dbus.exceptions.DBusException(
            f"no property {name}", name="org.freedesktop.DBus.Error.InvalidArgs"
        )

    @dbus.service.method(
        "org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}"
    )
    def GetAll(self, interface):
        if interface == AG_IFACE:
            return {"Address": dbus.String(AG_ADDRESS)}
        if interface == TRANSPORT_IFACE:
            return {
                "Codec": dbus.Byte(2),
                "State": dbus.String(transport_state()),
                "RejectSCO": dbus.Boolean(False),
            }
        return {}

    @dbus.service.method(TRANSPORT_IFACE, in_signature="", out_signature="")
    def Activate(self):
        if state["activate_failures"] > 0:
            state["activate_failures"] -= 1
            print("fake: transport not ready", flush=True)
            raise dbus.exceptions.DBusException(
                "InvalidState", name="org.pipewire.Telephony.Error.InvalidState"
            )
        state["audio"] = True
        print("fake: transport activated", flush=True)

    @dbus.service.method("org.ofono.VoiceCallManager", in_signature="", out_signature=CALLS_OUT)
    def GetCalls(self):
        return as_objects([
            (dbus.ObjectPath(path), {
                "State": dbus.String(call["state"]),
                "LineIdentification": dbus.String(call["number"]),
            })
            for path, call in state["calls"].items()
        ])

    @dbus.service.method("org.ofono.VoiceCallManager", in_signature="s", out_signature="")
    def Dial(self, number):
        path = f"{AG_PATH}/call{state['next']}"
        state["next"] += 1
        state["calls"][path] = {"state": "dialing", "number": str(number)}
        call_objects[path] = Call(path)
        print("fake: dialing", path, number, flush=True)

        def activate():
            call = state["calls"].get(path)
            if call and call["state"] == "dialing":
                call["state"] = "active"
                print("fake: active", path, flush=True)
            return False

        GLib.timeout_add(800, activate)

    @dbus.service.method("org.ofono.VoiceCallManager", in_signature="s", out_signature="")
    def SendTones(self, tones):
        print("fake: tones", tones, flush=True)

    @dbus.service.method("org.ofono.VoiceCallManager", in_signature="", out_signature="")
    def HangupAll(self):
        for path in list(state["calls"]):
            remove_call(path)


def remove_call(path):
    state["calls"].pop(path, None)
    obj = call_objects.pop(path, None)
    if obj is not None:
        obj.remove_from_connection()


def add_incoming():
    path = f"{AG_PATH}/call{state['next']}"
    state["next"] += 1
    state["calls"][path] = {"state": "incoming", "number": "+819011112222"}
    call_objects[path] = Call(path)
    print("fake: incoming", path, flush=True)
    return False


manager = Manager(bus, SESSION_PATH)
gateway = AudioGateway(bus, AG_PATH)

incoming_after = float(os.environ.get("CALLI_FAKE_INCOMING_SECONDS", "0"))
if incoming_after > 0:
    GLib.timeout_add(int(incoming_after * 1000), add_incoming)

print("fake: ready", flush=True)
GLib.MainLoop().run()
