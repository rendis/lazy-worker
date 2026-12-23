// Moves the windows of one app to a screen that Lazy Worker made for it, and back.
//
// Wayland tells no program about the windows of another one, so only the desktop can do this. It says nothing of any
// window: a caller names an app and a screen, and hears whether the app has a window.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const NAME = 'com.rendis.lazyworker.Windows';
const PATH = '/com/rendis/lazyworker/Windows';
const PROGRAM = '/usr/bin/lazy-worker';
const INTERFACE = `<node><interface name="${NAME}">
  <method name="Take"><arg type="s" name="app" direction="in"/><arg type="s" name="screen" direction="in"/><arg type="b" name="any" direction="out"/></method>
  <method name="Front"><arg type="b" name="focused" direction="out"/></method>
  <method name="GiveBack"/>
  <signal name="Any"><arg type="b" name="any"/></signal>
  <signal name="Focused"><arg type="b" name="focused"/></signal>
  <signal name="Dragged"/>
</interface></node>`;

/** The windows of one app on the screen of one caller. */
class Taken {
    /** `any` hears whether the app has a window there, `focused` whether one gets the keys, and `dragged` that a drag began to move one. */
    constructor(app, screen, {any, focused, dragged}) {
        Object.assign(this, {app, screen, any, windows: new Map()});
        this.focus = global.display.connect('notify::focus-window', () => focused(this.focused()));
        this.created = global.display.connect('window-created', (_, window) => {
            // A window knows its app and its place once it is drawn.
            const actor = window.get_compositor_private();
            const drawn = actor?.connect('first-frame', () => {
                actor.disconnect(drawn);
                if (this.owns(window)) this.move(window);
            });
        });
        const moves = [Meta.GrabOp.MOVING, Meta.GrabOp.MOVING_UNCONSTRAINED];
        this.grabbed = global.display.connect('grab-op-begin', (_, window, op) => {
            if (this.windows.has(window) && moves.includes(op)) dragged();
        });
        this.dropped = global.display.connect('grab-op-end', (_, window, op) => {
            if (this.windows.has(window) && moves.includes(op)) this.fill(window);
        });
        for (const window of this.all()) this.move(window);
    }

    /** A window of the app, or one that another program opened for it, such as the one to choose a file. */
    owns(window) {
        const parent = window.get_transient_for();
        return parent ? this.owns(parent) : Shell.WindowTracker.get_default().get_window_app(window)?.get_id() === this.app;
    }

    all() {
        return global.display.list_all_windows().filter(window => this.owns(window) && !window.is_skip_taskbar());
    }

    monitor() {
        return global.backend.get_monitor_manager().get_monitor_for_connector(this.screen);
    }

    move(window) {
        const monitor = this.monitor();
        if (monitor < 0 || this.windows.has(window)) return;
        this.windows.set(window, {
            frame: window.get_frame_rect(),
            maximized: window.is_maximized(),
            fullscreen: window.is_fullscreen(),
            minimized: window.minimized,
            // No bar on this screen brings a hidden window back.
            hidden: window.connect('notify::minimized', () => {
                if (window.minimized) window.unminimize();
            }),
            gone: window.connect('unmanaged', () => {
                this.windows.delete(window);
                if (this.windows.size === 0) this.any(false);
            }),
        });
        if (window.minimized) window.unminimize();
        if (window.is_fullscreen()) window.unmake_fullscreen();
        window.move_to_monitor(monitor);
        this.fill(window);
        if (this.windows.size === 1) this.any(true);
    }

    /** The picture is the whole screen, so the app fills it. */
    fill(window) {
        if (window.can_maximize() && !window.get_transient_for()) window.maximize();
    }

    focused() {
        return this.windows.has(global.display.focus_window);
    }

    front() {
        if (this.focused()) return true;
        const [last] = [...this.windows.keys()].sort((a, b) => b.get_user_time() - a.get_user_time());
        last?.activate(global.get_current_time());
        return this.focused();
    }

    /**
     * The screen that is now where a window was, or the main one. It is looked up each time, and never one that left: the
     * desktop ends, with everything open in it, when a window is sent to a screen that is not there.
     */
    home(frame) {
        const count = global.display.get_n_monitors();
        const there = index => index >= 0 && index < count;
        const found = global.display.get_monitor_index_for_rect(frame);
        if (there(found)) return found;
        const main = global.display.get_primary_monitor();
        return there(main) ? main : -1;
    }

    giveBack() {
        for (const heard of [this.focus, this.created, this.grabbed, this.dropped]) global.display.disconnect(heard);
        for (const [window, was] of this.windows) {
            window.disconnect(was.gone);
            window.disconnect(was.hidden);
            if (window.is_maximized() && !was.maximized) window.unmaximize();
            const home = this.home(was.frame);
            if (home >= 0) window.move_to_monitor(home);
            if (!was.maximized) window.move_resize_frame(false, was.frame.x, was.frame.y, was.frame.width, was.frame.height);
            if (was.fullscreen) window.make_fullscreen();
            if (was.minimized) window.minimize();
        }
        this.windows.clear();
    }
}

export default class LazyWorkerExtension extends Extension {
    enable() {
        this._taken = new Map();
        this._object = Gio.DBusExportedObject.wrapJSObject(INTERFACE, this);
        this._object.export(Gio.DBus.session, PATH);
        this._name = Gio.bus_own_name_on_connection(Gio.DBus.session, NAME, Gio.BusNameOwnerFlags.NONE, null, null);
    }

    disable() {
        for (const caller of [...this._taken.keys()]) this._end(caller);
        this._taken = null;
        this._object.unexport();
        this._object = null;
        Gio.bus_unown_name(this._name);
    }

    _end(caller) {
        const held = this._taken.get(caller);
        if (!held) return;
        this._taken.delete(caller);
        Gio.bus_unwatch_name(held.watch);
        held.taken.giveBack();
    }

    /** Only Lazy Worker may ask: the program behind the caller is read from the system. */
    _ours(caller) {
        try {
            const [pid] = Gio.DBus.session.call_sync('org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus', 'GetConnectionUnixProcessID',
                new GLib.Variant('(s)', [caller]), null, Gio.DBusCallFlags.NONE, 1000, null).deepUnpack();
            return GLib.file_read_link(`/proc/${pid}/exe`) === PROGRAM;
        } catch {
            return false;
        }
    }

    _answer(invocation, act) {
        const caller = invocation.get_sender();
        if (!this._ours(caller)) {
            invocation.return_dbus_error(`${NAME}.Refused`, 'only Lazy Worker may ask');
            return;
        }
        invocation.return_value(act(caller) ?? null);
    }

    TakeAsync([app, screen], invocation) {
        this._answer(invocation, caller => {
            this._end(caller);
            // The app goes to who asks last, and the other one hears that it has none.
            for (const [other, held] of this._taken) {
                if (held.taken.app !== `${app}.desktop`) continue;
                held.taken.any(false);
                this._end(other);
            }
            const tell = (signal, what = null) => Gio.DBus.session.emit_signal(caller, PATH, NAME, signal, what);
            const taken = new Taken(`${app}.desktop`, screen, {
                any: some => tell('Any', new GLib.Variant('(b)', [some])),
                focused: some => tell('Focused', new GLib.Variant('(b)', [some])),
                dragged: () => tell('Dragged'),
            });
            // The caller may die: its windows go back by themselves.
            const watch = Gio.bus_watch_name_on_connection(Gio.DBus.session, caller, Gio.BusNameWatcherFlags.NONE, null, () => this._end(caller));
            this._taken.set(caller, {taken, watch});
            return new GLib.Variant('(b)', [taken.windows.size > 0]);
        });
    }

    FrontAsync(_, invocation) {
        this._answer(invocation, caller => new GLib.Variant('(b)', [this._taken.get(caller)?.taken.front() ?? false]));
    }

    GiveBackAsync(_, invocation) {
        this._answer(invocation, caller => this._end(caller));
    }
}
