"""Check the packed Accel Axe particle selectors, model groups and native draw timing."""

from pathlib import Path
import struct
import tempfile

from unicorn.arm_const import UC_ARM_REG_S1, UC_ARM_REG_SP

from verify_native_fx import model_renderer
from verify_packed_release import KINDS, material_refs


def wait_fields(data):
    generators, joints = struct.unpack_from("<HH", data, 16)
    offsets = struct.unpack_from(f"<{joints}I", data, 48 + generators * 16)
    return [48 + offset + 100 for offset in offsets]


def verify_routes(effects, arc):
    for original, partial, skip, waits in (
        (8, 31, 20, [30, 34]),
        (9, 32, 24, [40, 44]),
        (10, 33, 26, [76, 80]),
        (11, 34, 22, [30, 46, 34, 26, 22, 30, 34, 40, 46]),
    ):
        data = bytearray(effects[original])
        for at, wait in zip(wait_fields(data), waits, strict=True):
            assert struct.unpack_from("<I", data, at)[0] == wait
            struct.pack_into("<I", data, at, max(0, wait - skip))
        assert effects[partial] == data, (original, partial)
    assert effects[34] == effects[35]

    # The same animated texture carries the normal and Full Accel flames.
    burner = effects[0]
    def wake_alpha(selector):
        data = effects[selector]
        return data[48 + (struct.unpack_from("<I", data, 52)[0] >> 8) + 75]
    def wake_size(selector):
        data = effects[selector]
        at = 48 + (struct.unpack_from("<I", data, 52)[0] >> 8)
        return max(struct.unpack_from("<4f", data, at + 40))
    assert wake_size(46) > wake_size(47) > 0
    assert abs(wake_size(6) / wake_size(46) - 1.32) < .001
    assert wake_alpha(6) >= 1.3 * wake_alpha(46)
    assert wake_alpha(47) < .15 * wake_alpha(46)

    def vertex_alpha(selector):
        data = effects[selector]
        at = 48 + (struct.unpack_from("<I", data, 52)[0] >> 8)
        name = data[at + 80:at + 144].split(b"\0")[0].decode()
        model = arc[name, KINDS[".mod"]]
        count, = struct.unpack_from("<I", model, 12)
        vertices, = struct.unpack_from("<I", model, 52)
        return model[vertices + 23:vertices + 24 * count:24]

    outer, normal = vertex_alpha(6), vertex_alpha(46)
    assert normal == vertex_alpha(47)
    assert sum(outer) > 1.25 * sum(normal)
    assert all((x == 0) == (y == 0) for x, y in zip(outer, normal, strict=True))
    assert wake_alpha(6) > wake_alpha(46) > wake_alpha(47) > 0
    for index in (3, 4, 5, 11, 12, 13):
        common, particle = struct.unpack_from("<II", burner, 48 + index * 16)
        mask, = struct.unpack_from("<I", burner, 48 + (common >> 12) * 16)
        at = 48 + (particle >> 8)
        assert mask == (1 if index < 10 else 2)
        tint = "f94000ff" if mask == 1 else "002af9ff"
        assert burner[at + 72:at + 80] == bytes.fromhex(tint) * 2
        assert burner[at + 112:at + 176].rstrip(b"\0") == rb"effect\xr_ax\t1"
        assert burner[at + 304:at + 368].rstrip(b"\0") == rb"effect\xr_ax\a1"


def verify_models(g, arc):
    # GU 0xA99A38 reads a start group and random range from each model layer.
    # 0xB49090 returns draw 0 for missing groups, which can hide broken exports.
    group_counts = {}
    for (path, kind), mod in arc.items():
        if kind != KINDS[".mod"] or not path.startswith("effect\\xr_ax\\"):
            continue
        count, materials = struct.unpack_from("<HH", mod, 8)
        groups, = struct.unpack_from("<I", mod, 32)
        table, vertices = struct.unpack_from("<II", mod, 48)
        assert groups == count
        model, rows = g.alloc(128), g.alloc(count * 48)
        g.cpu.mem_write(rows, mod[table:table + count * 48])
        g.put(model + 116, rows)
        g.put(model + 120, count)
        group_counts[path] = count
        for group in range(count):
            draw = g.run(0xB49090, model, group)
            binding = g.get(rows + draw * 48 + 4)
            assert binding & 4095 == group and (binding >> 12 & 4095) < materials, (path, group)
            if count == 37 and group == 10:
                # qe010_000 draw 36 starts 180 vertices into its 24-byte stream.
                first, = struct.unpack_from("<H", mod, table + draw * 48 + 40)
                assert binding >> 12 & 4095 == 8
                assert struct.unpack_from("<ee", mod, vertices + first * 24 + 16) == (220 / 1024, 54 / 1024)

    for (path, kind), data in arc.items():
        if kind != KINDS[".efl"]:
            continue
        for i in range(struct.unpack_from("<H", data, 16)[0]):
            word, = struct.unpack_from("<I", data, 52 + 16 * i)
            if word & 255 != 5:
                continue
            at = 48 + (word >> 8)
            name = data[at + 80:at + 144].split(b"\0")[0].decode()
            selector, = struct.unpack_from("<I", data, at + 256)
            start, span = selector >> 12 & 1023, selector >> 22
            assert start + span < group_counts[name], (path, i, name, start, span)

    # The nozzle atlas, jet loop and launch flash need transparent padding.
    sheets = {r"effect\xr_ax\t1"}
    for model, count in group_counts.items():
        if count == 37 or model == r"effect\xr_ax\m7":
            sheets.update(material_refs(arc[model, KINDS[".mrl"]]))
    for name in sheets:
        pixels = arc[name, KINDS[".tex"]][24:]
        assert 0 in pixels[3::4] and max(pixels[3::4]) > 0
        assert all(a or not (r or g or b) for r, g, b, a in struct.iter_unpack("4B", pixels)), name
    print("XR model group lookup, jet UVs and transparent padding passed")


def verify_draw_timing(g, arc, effects):
    # Supply archived model paths to the existing GU native EFL replay.
    with tempfile.TemporaryDirectory() as root:
        for (name, kind), data in arc.items():
            if kind == KINDS[".mod"] and name.startswith("effect\\xr_ax\\"):
                path = Path(root, name.replace("\\", "/") + ".mod")
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
        load, _, draw = model_renderer(g, Path(root), depth_scene=True)
        for selector, first in ((8, 30), (31, 10), (32, 16), (33, 50)):
            data = effects[selector]
            unit = g.alloc(528)
            g.run(0x9B8DF8, unit)
            g.put(unit + 244, load(data))
            assert g.run(0x9BDA64, unit) == 1
            gen = g.get(unit + 496)
            g.put(unit + 272, 1)
            for frame in range(first + 1):
                g.run(0x9B9668, unit)
                g.run(0xA5A48C, gen)
                g.run(0x9B975C, unit)
                g.run(0xA94C10, gen)
                assert bool(draw(gen)) == (frame == first), (selector, frame)
    print("XR native first slash draw at +30, +10, +16 and +50 passed")


def verify_followups(g, actor, set_action, dispatch, press, meter, contact, hits, sounds):
    # Contact tests have already populated the hunter skeleton.
    emitted = []
    handle, parent = g.alloc(8), g.alloc(4)
    g.put(g.get(actor) + 304, parent)
    g.put(0x188A0D4, g.alloc(128))
    g.put(0x2126F48, g.alloc(128))

    # setup_controller records the request only. Also capture the start
    # frame passed to the motion entry in s1 by mhgu_style_motion.
    gait_changes = []

    def motion(_, __, request, ___):
        g.cpu.mem_write(actor + 1204, struct.pack("<H", request & 0xffff))
        g.put(actor + 1280, g.cpu.reg_read(UC_ARM_REG_S1))
        if request & 0xffff == 1026:
            gait_changes.append((request & 0xffff, struct.unpack("<f", g.cpu.mem_read(actor + 1280, 4))[0]))
        return 1

    g.cpu.hook_del(g.traps.pop(0x53A06C))
    g.stub(0x53A06C, motion)

    units, stopped = [], []

    def spawn(_, unit, *_args):
        units.append(unit)
        emitted.append(g.get(g.cpu.reg_read(UC_ARM_REG_SP)))
        return 1

    for addr, fn in ((parent, lambda *_: actor), (0x3268D8, lambda *_: handle),
                     (0x3288C4, lambda size, *_: g.alloc(size)), (0x328900, lambda *_: 0),
                     (0x3267D0, spawn), (0x326C78, lambda *_: 0)):
        g.stub(addr, fn)
    g.stub(0x32A400, lambda unit, mode, *_: stopped.append((unit, mode)))
    for state, clip, entry, selector in ((3, 1401, 20, 31), (20, 1402, 24, 32), (28, 1402, 24, 32), (21, 1404, 22, 35)):
        emitted.clear()
        set_action(16, 0x8000 + state)
        g.put(actor + 10057, 1)
        g.run(dispatch, actor)
        assert not emitted, (state, emitted)
        end = 44 if state == 28 else 23
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", end, end))
        g.run(dispatch, actor)
        assert g.half(actor + 1204) == clip
        assert struct.unpack("<f", g.cpu.mem_read(actor + 1280, 4))[0] == entry
        assert emitted == [selector], (state, emitted)
    for state, selector in ((6, 5), (22, 25), (2, 10), (29, 10)):
        emitted.clear()
        set_action(16, 0x8000 + state)
        g.put(actor + 10057, 1)
        g.run(dispatch, actor)
        assert emitted == [selector], (state, emitted)
    print("XR follow-up clips and native particle spawn selectors passed")

    # A staggered X+A starts a real opener. Its delayed generators must
    # be stopped before they can fire over the charge pose.
    # Real weapon parent rather than a fallback to the hunter root.
    weapon, vt, get_parent = g.alloc(1600), g.alloc(320), g.alloc(4)
    g.put(actor + 9120, weapon)
    g.put(weapon, vt)
    g.put(weapon + 1172, g.alloc(160 * 7))
    g.put(weapon + 1176, g.alloc(256))
    g.put(vt + 304, get_parent)
    g.stub(get_parent, lambda *_: weapon)
    for source, selector in ((6, 5), (22, 25), (25, 19)):
        emitted.clear()
        units.clear()
        set_action(16, 0x8000 + source)
        g.run(dispatch, actor)
        assert emitted == [selector], (source, emitted)
    set_action(1, 0)
    press(0)
    press(0x120)  # Consume Full Accel left by the aerial replay.
    press(0)

    for step in (1, 2):
        emitted.clear()
        units.clear()
        stopped.clear()
        set_action(16, 0x8006)
        g.run(dispatch, actor)
        assert emitted == [5], emitted
        # The opener also clears the previous replay action’s tracked unit.
        stopped.clear()
        gait_changes.clear()
        for f in range(step, 144 + step, step):
            if f == 54:
                set_action(16, 0x8007)
                g.run(dispatch, actor)
            frame = max(0, f - 54)
            g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 138))
            press(0, strength=100, elapsed=step)
            if f >= 54:
                age = f - 54 + step
                removed = (age > 48) + (age > 84)
                assert emitted == [5, 47, 46, 6], (f, emitted)
                # The launch unit retires on entry to the running loop.
                assert stopped == [(u, 1) for u in [units[0], *units[::-1][:removed]]], (f, stopped)
        assert gait_changes == [(1026, 0.)], gait_changes
        assert emitted == [5, 47, 46, 6], emitted
        press(0x40, strength=100, elapsed=step)
        press(0, strength=100, elapsed=step)
        assert g.half(actor + 9482) == 0x8019
        g.run(dispatch, actor)
        assert emitted == [5, 47, 46, 6, 19], emitted
        assert stopped == [(u, 1) for u in [units[0], *units[3:0:-1]]], stopped
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", 60., 60.))
        press(0, strength=100, elapsed=step)
        assert g.half(actor + 9482) == 0x8007
        g.run(dispatch, actor)
        assert emitted[-3:] == [47, 46, 6], emitted
        set_action(1, 0)
        press(0)
    g.put(actor + 9120, 0)
    print("XR dash and reboost retain wake without rear flames at 30/60 Hz")

    for first, selector in ((0x100, 11), (0x20, 8), (0x120, None)):
        set_action(16, 0x8000)
        g.run(dispatch, actor)
        for _ in range(4):
            g.run(contact, actor, 18, 0x3F800000, 0)
        set_action(1, 0)
        press(0)
        emitted.clear()
        units.clear()
        stopped.clear()
        press(first)
        if selector:
            g.run(dispatch, actor)
            assert emitted == [selector] and not stopped, (first, emitted, stopped, g.half(actor + 9482), meter())
        for frame in (2, 4, 6, 8):
            g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 191))
            press(0x120)
        assert g.half(actor + 9482) == 0x800b and meter()[0] == 70
        g.run(dispatch, actor)
        assert g.half(actor + 1204) == 1415
        assert emitted == ([selector] if selector else [])
        assert stopped == [(unit, 1) for unit in units], (first, emitted, units, stopped)
    print("XR neutral X+A cancels pending A and X particles on charge entry")

    # GU's priority branch bypasses the equipment update, sometimes with
    # the old private slot still selected. Cleanup must run before it.
    forced_dispatch = g.get(g.get(actor) + 752)
    g.stub(forced_dispatch, lambda *_: 0)
    g.stub(0x2B99D4, lambda *_: 0)
    g.stub(g.originals[0x32A104], lambda *_: 0)

    def force(locked):
        g.cpu.mem_write(actor + 9493, bytes([4 if locked else 0]))

    def begin(state):
        set_action(1, 0)
        press(0)
        emitted.clear()
        units.clear()
        stopped.clear()
        set_action(16, 0x8000 + state)
        g.run(dispatch, actor)

    for step in (1, 2):
        begin(7)
        assert emitted == [47, 46, 6]
        force(True)
        press(0, strength=100, elapsed=step)
        assert stopped == [(u, 1) for u in units], ("forced dash", units, stopped)
        set_action(64, 6)
        press(0, strength=100, elapsed=step)
        force(False)
        press(0, strength=100, elapsed=step)
        set_action(1, 0)
        press(0, strength=100, elapsed=step)
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
        assert stopped == [(u, 1) for u in units]

        # One generator list already finished in GU. A direct knockback
        # without a priority tick must retire only the remaining lists.
        begin(7)
        assert emitted == [47, 46, 6]
        g.run(g.hooks[0x32A104], units[1])
        set_action(64, 6)
        press(0, elapsed=step)
        assert stopped == [(units[0], 1), (units[2], 1)]

        # A pending heavy hit and its delayed EFL must not follow a flinch.
        begin(2)
        assert emitted == [10]
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", 66., 185.))
        press(0x100, elapsed=step)
        before = len(hits), len(sounds)
        set_action(64, 0)
        press(0x100, elapsed=step)
        assert stopped == [(units[0], 1)], ("heavy flinch", stopped)
        # Even a later dispatch of the old slot cannot own the reaction's clock.
        set_action(16, 0x8002)
        g.cpu.mem_write(actor + 5, b"\1")
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", 90., 185.))
        press(0x100, elapsed=step)
        assert before == (len(hits), len(sounds)) and emitted == [10]
        assert g.half(actor + 9478) == 1

        # A different packed motion can precede the action-group change.
        begin(1)
        g.cpu.mem_write(actor + 1204, struct.pack("<H", 99))
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", 62., 152.))
        before = len(hits), len(sounds)
        press(0, elapsed=step)
        assert before == (len(hits), len(sounds)) and stopped == [(units[0], 1)]

        # Holding X+A through damage must not build the next neutral charge.
        begin(0)
        set_action(64, 6)
        for _ in range(10):
            press(0x120, elapsed=step)
        set_action(1, 0)
        for _ in range(10):
            press(0x120, elapsed=step)
            assert g.half(actor + 9478) == 1, "old held chord escaped damage"
        press(0)
        press(0x20)
        assert g.half(actor + 9482) == 0x8000

        # GU keeps control through knockback and get-up. Hold R+A from
        # before the hit, press in the air, or press again after landing.
        for first in (-4, -2, 4, 28, 48):
            begin(0)
            for _ in range(4):
                g.run(contact, actor, 18, 0x3F800000, 0)
            assert meter()[0] == 100
            press(0x140 if first == -4 else 0, elapsed=step)
            set_action(64, 6)
            g.cpu.mem_write(actor + 5, b"\1")
            press(0x140 if first < 0 else 0, elapsed=step)
            g.cpu.mem_write(actor + 5, b"\2")
            for frame in range(0, 54, step):
                press(0x140 if frame >= first else 0, elapsed=step)
                assert (g.half(actor + 9478), g.half(actor + 9482)) == (64, 6), (step, first, frame)
            assert meter()[0] == 100 and emitted == [8] and stopped == [(units[0], 1)]
            set_action(1, 0)
            for _ in range(4):
                press(0x140, elapsed=step)
                assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
        press(0, elapsed=step)
        press(0x140, elapsed=step)
        press(0x140, elapsed=2)
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (16, 0x800d)
        assert meter()[0] == 96
        g.run(dispatch, actor)
        assert g.half(actor + 1204) == 1421
    set_action(1, 0)
    press(0)
    for pc in (0x32A400, forced_dispatch, 0x2B99D4, g.originals[0x32A104]):
        g.cpu.hook_del(g.traps.pop(pc))
    print("XR priority knockback, wake cleanup, stale input, delayed FX and motion replacement passed")
    print("XR R+A leaves GU knockback intact and requires a fresh press after get-up at 30/60 Hz")
