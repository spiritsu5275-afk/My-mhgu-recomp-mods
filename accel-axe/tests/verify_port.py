"""Replay the built MHXR weapon with GU 1.4 and the local SDK in Unicorn."""

import argparse
import itertools
import json
from pathlib import Path
import re
import struct
import sys

from unicorn import UC_HOOK_CODE, arm_const as arm

ROOT = Path(__file__).resolve().parents[1]
REPO = ROOT.parents[1]
NX = ROOT / "dist/accel-axe/romfs/nativeNX"
PLUGIN = NX / "plugins/accel_axe.nro"
sys.path[:0] = [str(REPO / subdir) for subdir in (
    "tools/tests", "plugins/mhgu-sdk-runtime/tests", "plugins/great-sword-extreme/tests",
    "plugins/magnet-spike/tests",
)]
from verify_packed_release import KINDS, assets, material_refs, sound_refs
from verify_style import (
    CHANGE_ACTION, DECODE, ENCODE, INIT_HUNTER, MANAGER, PROVIDER, PROVIDER_BASE, WEAPON_DISPATCH,
    api_for, boot, character_save, pause_and_resume, select_character, setup_controller,
)
from verify_manual import expand
from verify_native_fx import binding_stack
from verify_inputs import NativePad
from verify_dash import verify_air_landing, verify_recovery_poses, verify_recovery_tilt
from verify_axe_contacts import verify_contacts
from verify_axe_fx import verify_draw_timing, verify_followups, verify_models, verify_routes

CATALOG = json.loads((NX / "table/equipment/weapon/w18/accel_axe.json").read_bytes())
ITEMS = CATALOG["equipments"]


def verify_wave(name, wave):
    """Decode the packed mono DSP frames, excluding the alignment padding."""
    size, = struct.unpack_from("<I", wave, 8)
    samples, rate = struct.unpack_from("<II", wave, 96)
    assert samples >= 128 and 8000 <= rate <= 96000, name
    frames = (samples + 13) // 14
    assert size == frames + (samples + 1) // 2 and 120 + size <= len(wave), name
    coefs = list(struct.iter_unpack("<hh", wave[24:56]))
    prev = older = energy = tail = 0
    for first in range(0, samples, 14):
        at = 120 + first // 14 * 8
        pred, scale = divmod(wave[at], 16)
        assert pred < len(coefs) and scale <= 12, (name, first, pred, scale)
        a, b = coefs[pred]
        for j in range(min(14, samples - first)):
            byte = wave[at + 1 + j // 2]
            nibble = byte & 15 if j % 2 else byte >> 4
            delta = nibble if nibble < 8 else nibble - 16
            value = ((a * prev + b * older + 1024) >> 11) + (delta << scale)
            assert -32768 < value < 32767, (name, first + j, value)
            older, prev = prev, value
            energy += value * value
            if first + j >= samples - 128:
                tail = max(tail, abs(value))
    # Stock XR cues fade to silence. Decoding the FWSE tags produced a
    # full-scale click here, even on the quietest swings.
    assert tail < 1024, (name, tail)
    assert energy / samples > 2048**2, (name, "unexpectedly quiet")


def verify_assets():
    nro = PLUGIN.read_bytes()
    assert nro[16:20] == b"NRO0" and struct.unpack_from("<I", nro, 24)[0] == len(nro)
    assert b"mhgu::WeaponRegistryV9" in nro and b"mhgu::WeaponRegistryV7" not in nro
    assert CATALOG == json.loads((ROOT / "equipment.json").read_bytes())
    assert CATALOG["weapon"] == 18 and CATALOG["archive"] == r"arc\xr\accel_axe"
    assert [item["id"] for item in ITEMS] == [4609, 4610, 4611, 4865, 4866, 4867]
    assert [item.get("element", 0) for item in ITEMS] == [0, 1, 3, 5, 1, 0]
    arc = assets(NX / "arc/xr/accel_axe.arc")
    order = {key: i for i, key in enumerate(arc)}
    for item, model in zip(ITEMS, (1, 2, 3, 7, 6, 5), strict=True):
        assert item["model"] == rf"weapon\xr\accel_axe\acaxe{model:03}"
        mod = arc[item["model"], KINDS[".mod"]]
        assert mod.startswith(b"MOD\0\xd4\0")
        count, = struct.unpack_from("<H", mod, 6)
        bones, = struct.unpack_from("<I", mod, 36)
        mapping = bones + count * (24 + 64 + 64)
        for joint, low, high in ((4, 99., 102.), (5, 125., 128.), (7, -0.01, 0.01)):
            index = mod[mapping + joint]
            assert index < count and mod[bones + 24 * index] == joint
            z, = struct.unpack_from("<f", mod, bones + 24 * count + 64 * index + 56)
            assert low <= z <= high, (model, joint, z)
    for key, data in arc.items():
        name, kind = key
        assert name.startswith(("weapon\\xr\\accel_axe\\", "effect\\xr_ax\\", "player\\hit\\xr_ax\\",
                                "player\\mot\\xr_ax\\", "GUI\\xr_ax\\", "sound\\se\\pl\\xr_ax\\")), name
        if kind == KINDS[".mrl"]:
            for tex in material_refs(data):
                assert order[tex, KINDS[".tex"]] < order[key]
            assert order[key] < order[name, KINDS[".mod"]]
        if kind == KINDS[".efl"]:
            for path in re.findall(rb"effect\\[^\0]+", data):
                assert any(n == path.decode() and i < order[key] for (n, _), i in order.items()), path
    pel_name = r"effect\xr_ax\particles"
    pel = arc[pel_name, KINDS[".pel"]]
    assert struct.unpack_from("<4s3I", pel) == (b"PEL\0", 15, 0, 37)
    routes = (ROOT / "target/assets/routes.bin").read_bytes()
    assert len(routes) == 37 * 4 and routes in nro
    assert {n for n, k in arc if k == KINDS[".efl"]} == {rf"effect\xr_ax\e{i}" for i in range(30)}
    at = 16
    effects = {}
    for index, selector in enumerate([*range(7), *range(8, 36), 46, 47]):
        assert struct.unpack_from("<HH", routes, 4 * index) == (selector, 1)
        name = pel[at + 1:at + 1 + pel[at]].decode()
        assert order[name, KINDS[".efl"]] < order[pel_name, KINDS[".pel"]]
        effects[selector] = arc[name, KINDS[".efl"]]
        at += 2 + pel[at]
        assert struct.unpack_from("<H", pel, at + 48)[0] == selector
        mask, = struct.unpack_from("<I", pel, at + 72)
        assert mask == (2 if selector in (1, 3, 12, 21, 29, 35) else 1)
        at += 160
    assert pel[at:] == bytes(4)
    verify_routes(effects, arc)
    for bank, count in (("weapon", 5), ("common", 21)):
        path = rf"sound\se\pl\xr_ax\{bank}"
        srqr = arc[path, KINDS[".srqr"]]
        assert struct.unpack_from("<4sII", srqr) == (b"SRQR", 5, count)
        sbkr = path, KINDS[".sbkr"]
        waves = list(sound_refs(arc[sbkr]))
        assert len(waves) == count
        for i, (wave, _) in enumerate(waves):
            key = wave, KINDS[".adpcm"]
            assert order[key] < order[sbkr] < order[path, KINDS[".srqr"]]
            assert struct.unpack_from("<H", srqr, 52 + 132*i)[0] == 4096 + i
            verify_wave(wave, arc[key])
    for name, expected in {
        r"player\mot\xr_ax\0": {1, 2, 3, 4, 9, 11, 12, 13, 21, 22, 23, 25, 26, 27},
        r"player\mot\xr_ax\2": {1, 2, 3},
        r"player\mot\xr_ax\4": {*range(1, 13), 14, 15, 18, 19, 20, 21, 22, 40, 41, 42, 43, 51, 52, 53, 54, 55},
        r"weapon\xr\accel_axe\mot\0": {0, 1, 2, 6, 7},
    }.items():
        data = arc[name, KINDS[".lmt"]]
        assert data[:6] == b"LMT\0C\0"
        count = struct.unpack_from("<H", data, 6)[0]
        offsets = struct.unpack_from(f"<{count}I", data, 8)
        if name == r"player\mot\xr_ax\0":
            assert count <= 28 or not offsets[28]
            assert struct.unpack_from("<Ii", data, offsets[9] + 8) == (81, -1)
        assert all(8 + 4*count <= offsets[i] < len(data) - 56 for i in expected), name
    wg = arc[r"weapon\xr\accel_axe\mot\0", KINDS[".lmt"]]
    for slot in (0, 1, 2, 6, 7):
        header, = struct.unpack_from("<I", wg, 8 + slot * 4)
        tracks, count = struct.unpack_from("<II", wg, header)
        joints = {wg[tracks + 36 * i + 3] for i in range(count)}
        assert 7 in joints and not joints.intersection({4, 5}), (slot, joints)
    for label in ["burst", "crescent", "shot", "rising", "heavy", "dive", "slam", *(f"melee_{i}" for i in range(1, 10))]:
        assert arc[rf"player\hit\xr_ax\{label}", KINDS[".hts"]][:8] == b"HTS\0\x15\x10\x13\x20"
    for tex, dims in ((arc[r"GUI\xr_ax\gauge", KINDS[".tex"]], (1280, 1024)),
                      ((NX / "GUI/xr_accel_axe/icon.tex").read_bytes(), (64, 64))):
        size, = struct.unpack_from("<I", tex, 8)
        assert tex[:4] == b"TEX\0" and (size >> 6 & 8191, size >> 19) == dims
        assert len(tex) == 24 + dims[0]*dims[1]*4 and any(tex[24:])
    print(f"XR archive: {len(arc)} resources, six models, four motion banks, 16 HTS files, 37 routes, 26 cues and HUD")
    return arc, effects


def load(elf, order, save):
    g = boot(elf, save, ())
    callbacks = {}
    for path in order:
        if path == PLUGIN and order[0] == PROVIDER:
            for name, magic, offset in (("WeaponRegistryV9", b"WPN9", 0), ("WeaponMeter", b"WMTR", 0),
                                        ("WeaponPartMotion", b"WPMT", 0),
                                        ("IndependentMelee", b"IMEL", 4), ("StylePositionState", b"SPOS", 0)):
                addr = g.get(api_for(g, b"mhgu::" + name.encode(), magic) + offset)
                g.cpu.hook_add(UC_HOOK_CODE, lambda cpu, *_, key=name: callbacks.setdefault(
                    key, []).append(cpu.reg_read(arm.UC_ARM_REG_R1)), begin=addr, end=addr)
        exports = g.load(path, PROVIDER_BASE if path == PROVIDER else 0x9200000)
        for cb in ("forge_onLoad", "forge_onInit"):
            g.run(exports[cb], MANAGER)
    assert not any("failed" in msg.lower() for _, msg in g.logs), g.logs
    select_character(g, 0)
    api = api_for(g, b"mhgu::WeaponRegistryV9", b"WPN9")
    for item in ITEMS:
        ident = item["id"]
        base = g.run(g.get(api + 24), ident)
        assert base and g.half(base + 2) == 18, (ident, g.logs)
        assert g.string(g.run(g.get(api + 32), ident, 0)) == item["model"]
        for i, level in enumerate(item["levels"]):
            row = g.run(g.get(api + 28), ident, i)
            assert struct.unpack("<3hBb3Bx", g.cpu.mem_read(row, 12)) == (
                level["attack"], level.get("element_value", 0), 0, 0, level.get("affinity", 0),
                level["slots"], level["sharpness_type"], level["sharpness_level"])
        assert not g.run(g.get(api + 28), ident, len(item["levels"]))
    assert not g.run(g.get(api + 24), 4612)
    assert all(len(v) == 1 for v in callbacks.values())
    return g, api, {k: v[0] for k, v in callbacks.items()}


def verify_manual(g):
    pages = [expand(p) for p in (ROOT / "src/manual.txt").read_text().strip().split("\n\n")]
    panel, cursor, vt, arrows, current = (g.alloc(n) for n in (1520, 100, 80, 140, 4))
    g.put(panel + 84, arrows)
    g.put(cursor, vt)
    g.put(vt + 36, current)
    g.stub(current, lambda *_: page)
    g.cpu.mem_write(panel + 81, bytes((15, 0, 255)))
    for addr in (0x54533C, 0x56E538, 0x56E6A8, 0x65EB68, 0x54EDEC, 0x600DE4, 0x54EE34,
                 0x56E528, 0x56E530, 0x550354, 0x56E6FC, 0x65D424, 0x65D464):
        g.stub(addr, lambda *_: 0)
    texts = []
    g.stub(0x56E808, lambda _, group, field, ptr: texts.append(g.string(ptr)) or 0)
    g.run(g.hooks[0x646A3C], panel, cursor)
    assert g.cpu.mem_read(panel + 80, 1)[0] == len(pages)
    for page, expected in enumerate(pages):
        texts.clear()
        g.run(g.hooks[0x646AD0], panel)
        if "\t" in expected:
            assert all(part in texts for line in expected.splitlines() for part in line.split("\t"))
        else:
            assert expected.replace("\n", "\r\n") in texts
    panel = g.alloc(1520)
    dialog, pad = g.alloc(128), g.alloc(27704)
    g.put(0x188C670, pad)
    g.stub(0x65E580, lambda *_: 0)
    g.stub(0x65EFD0, lambda *_: dialog)
    texts.clear()
    g.stub(0x65F190, lambda _, body, *_args: texts.append(g.string(body)) or 1)
    g.put(pad + 27644, 0x2000)
    for page in pages:
        g.run(g.hooks[0x5CB780], panel)
        assert page.replace("\t", "　").replace("\n", "\r\n") in texts[-1]
        g.put(pad + 27644, 0x20)
    g.stub(0x64C600, lambda *_: 0)
    g.put(pad + 27644, 0x4000)
    g.run(g.hooks[0x5CB780], panel)
    print(f"Hunter's Notes and pause menu displayed all {len(pages)} pages")


def verify_trade(elf, save, smith):
    from verify_trade import A, B, DOWN, Facility, preview_meshes, setup_items, verify_save

    g, api, _ = load(elf, (PROVIDER, PLUGIN), save)
    instance = g.get(api + 16)
    wallet = g.get(0x1897F78)
    g.put(wallet + 36, 10000)
    g.put(0x188C670, g.alloc(27704))
    pouch, _, _ = setup_items(g)
    records = g.get(g.get(g.get(0x18583A8) + 28) + 108)
    g.cpu.mem_write(records + 56 * 9 + 14, b"\x0a")
    g.put(pouch + 26, 9 | 4 << 16)
    g.stub(0xB84114, lambda *_: 0)
    facility = Facility(g, smith)
    facility.connect()
    if smith:
        g.put(facility.owner + 12816, g.alloc(160))
        g.stub(0x4AD0E8, lambda *_: 0)
    facility.open("爆速斧", 253)
    assert facility.rows == {i: item["name"] for i, item in enumerate(ITEMS)}, facility.rows
    if smith:
        with preview_meshes(g, g.alloc(40032)) as check:
            for index, item in enumerate(ITEMS):
                if index:
                    facility.press(DOWN)
                check(item["model"])
    facility.press(A)
    facility.press(A)
    facility.answer_equip(False)
    result = g.alloc(8)
    assert g.run(instance, 2, result)
    assert g.half(result + 4) == (4867 if smith else 4609)
    assert g.get(wallet + 36) == 10000 - (150 if smith else 300)
    assert g.half(pouch + 28) == (3 if smith else 4)
    if not smith:
        return
    facility.press(B)
    facility.press(B)
    assert facility.render_category()[3] == "扩展装备强化"
    g.run(0x557D90, facility.cursor, 2)
    facility.press(DOWN)
    facility.press(A)
    facility.press(A)
    facility.press(A)
    facility.press(A)
    facility.press()
    assert g.run(instance, 1, result) and (g.half(result + 4), g.half(result + 6)) == (4865, 1)
    assert g.get(wallet + 36) == 9650 and g.half(pouch + 28) == 2
    verify_save(g, instance, result, last_instance=2)
    assert g.half(result + 4) == 4867
    print("Shop, smith, six previews, legacy ID upgrade, potion costs and save reload passed")


def preload(g, actor, arc):
    # Parse the real HTS data in GU and emulate the resource manager's
    # rMotionList headers, request tables and ready flags.
    for addr in (0x7AF37C, 0x7AF3A0):
        g.stub(addr, g.alloc)
    getter = g.alloc(4)
    g.stub(getter, lambda shape, index, *_: g.get(g.get(shape + 104) + 4 * index))
    shapes = {}
    for (name, kind), data in arc.items():
        if kind == KINDS[".hts"]:
            obj, raw, vt = (g.alloc(n) for n in (112, len(data), 72))
            g.cpu.mem_write(raw, data)
            g.put(obj, vt)
            g.put(vt + 68, getter)
            g.put(obj + 80, 1)
            g.put(obj + 100, raw)
            assert g.run(0x16A1D8, obj) == 1
            shapes[name] = obj
    manager, vt, load, release = (g.alloc(n) for n in (128, 64, 4, 4))
    g.put(manager, vt)
    g.put(vt + 48, load)
    g.put(vt + 60, release)
    g.stub(release, lambda *_: 0)
    g.put(0x2126A64, manager)
    paths, banks, sounds, hits = [], {}, [], []

    def resource(_, kind, path, flags):
        name = g.string(path)
        paths.append(name)
        assert flags == (1 if kind in (0x2125210, 0x1857810) else 2)
        if kind == 0x1857810:
            return shapes[name]
        obj = g.alloc(228)
        g.put(obj + 80, 1)
        if kind == 0x2124DF0:
            assert name == CATALOG["archive"]
        elif kind == 0x2125210:
            data = arc[name, KINDS[".lmt"]]
            count, = struct.unpack_from("<H", data, 6)
            header = g.alloc(8 + 4 * count)
            g.cpu.mem_write(header, data[:8 + 4 * count])
            g.put(obj + 100, header)
        elif kind == 0x2125BEC:
            data = arc[name, KINDS[".srqr"]]
            count, = struct.unpack_from("<I", data, 8)
            rows = g.alloc(132 * count)
            g.cpu.mem_write(rows, data[52:52 + 132 * count])
            g.put(obj + 104, count)
            g.put(obj + 108, rows)
            banks[obj] = name
        elif kind == 0x21255D0:
            assert (name, KINDS[".tex"]) in arc
            g.put(obj + 220, 1280)
            g.put(obj + 224, 1024)
        else:
            assert kind == 0x1889FDC and (name, KINDS[".pel"]) in arc
        return obj

    g.stub(load, resource)
    g.put(0x1896F5C, g.alloc(512))
    g.stub(0x4EEAA4, lambda _, group, bank, cue: sounds.append((banks[bank], cue)) or 1)
    submit = g.get(api_for(g, b"mhgu::IndependentMelee", b"IMEL"))
    def observe_strike(cpu, *_):
        hits.append((cpu.reg_read(arm.UC_ARM_REG_R0), g.half(cpu.reg_read(arm.UC_ARM_REG_R1) + 8),
                     cpu.reg_read(arm.UC_ARM_REG_R2), cpu.mem_read(cpu.reg_read(arm.UC_ARM_REG_R1) + 10, 1)[0]))

    g.cpu.hook_add(UC_HOOK_CODE, observe_strike, begin=submit, end=submit)
    serial = itertools.count(1)
    g.stub(0x16B920, lambda *_: next(serial))
    g.stub(0x13EFDC4, lambda dest, size, *_: g.cpu.mem_write(dest, bytes(size)))
    for offset in (12320, 12504):
        g.run(0x1687A8, actor + offset)
    for female in (0, 1):
        g.cpu.mem_write(g.get(actor + 5060) + 1240, bytes([female]))
        assert g.run(g.hooks[INIT_HUNTER], actor) == 7
        for clip in (5002, 5003, 5009, 0x10000 | 1026, 0x10000 | 1401, 0x10000 | 1452):
            packed = g.run(ENCODE, actor, clip)
            assert packed < 0xFFFF and g.run(DECODE, actor, packed) == clip
    expected = {name for name, k in arc if k in {KINDS[".hts"], KINDS[".pel"], KINDS[".srqr"]}
                or name.startswith("player\\mot\\") or name == r"GUI\xr_ax\gauge"}
    assert paths[0] == CATALOG["archive"] and set(paths[1:]) == expected and len(paths) == 1 + len(expected), paths
    return hits, sounds, shapes


def verify_dash_damage(g, actor, set_action, press, attack, contact, hits, full=False):
    def refill():
        attack(0x20, 0, 1401)
        for _ in range(4):
            g.run(contact, actor, 18, 0x3F800000, 0)

    def tick(frame, keys=0):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 180.))
        press(keys, strength=100, elapsed=step)

    for step in (1, 2):
        for age, lunge, dash, spin in (
            (48, 28, [30, 20], [19, 15, 22, 19, 24, 37]),
            (48 + step, 26, [28, 19], [18, 15, 21, 18, 23, 36]),
            (84, 26, [28, 19], [18, 15, 21, 18, 23, 36]),
            (84 + step, 25, [27, 18], [17, 14, 20, 17, 22, 34]),
        ):
            for keys, slot, powers in ((0x20, 9, [lunge]), (0x60, 27, dash),
                                       (0x100, 10, spin), (0x160, 10, spin)):
                refill()
                set_action(16, 0x8007)
                g.run(WEAPON_DISPATCH, actor)
                for f in range(step, age + 1, step):
                    tick(f % 23, keys if f >= age - (2 if keys == 0x60 else 0) else 0)
                assert g.half(actor + 9482) == 0x8000 + slot, (age, keys, g.half(actor + 9482))
                g.run(WEAPON_DISPATCH, actor)
                before = len(hits)
                for frame in (18, 24, 30, 38, 50, 68, 88):
                    tick(frame)
                actual = [(v, bonus) for _, v, _, bonus in hits[before:]]
                assert actual == [(v, 15 if full else 0) for v in powers], (age, keys, actual)
                if slot == 27:
                    for f in range(90, 93, step):
                        tick(f, 0x60)
                    g.run(WEAPON_DISPATCH, actor)
                    tick(24)
                    assert [v for _, v, _, _ in hits[before:]] == dash + [27, 18], hits[before:]
    refill()
    set_action(1, 0)
    press(0)
    print("XR dash damage tier boundaries, six-hit lock and repeat reset passed, Full Accel:", full)


def verify_boost(g, actor, set_action, press, meter, full=False):
    loop, pivot, brake = (16, 0x8007), (16, 0x8019), (16, 0x8008)
    saved = bytes(g.cpu.mem_read(actor + 5088, 8))
    # Run GU's continuous drain instead of the generic replay stub.
    g.cpu.hook_del(g.traps.pop(0x2A5CE4))

    def value(offset):
        return struct.unpack("<f", g.cpu.mem_read(actor + offset, 4))[0]

    def stride(frame=None):
        frame = value(1280) if frame is None else frame
        t = min(1., max(0., (frame - 20.) / 72.))
        coast = min(1., max(0., (frame - 70.) / 38.))
        return 1.1 - .3*t*t*(3 - 2*t) - .2*coast*coast*(3 - 2*coast)

    def rate(factor, frame=None):
        expected = .85 * factor * (1.1 if full else 1.) / stride(frame)
        for offset in (5296, 1292):
            assert abs(value(offset) - expected) < .001, (step, offset, value(offset), expected)

    def tick(keys=0, frame=4, end=23):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, end))
        press(keys, strength=100, elapsed=step)
        return g.half(actor + 9478), g.half(actor + 9482)

    for step in (1, 2):
        g.cpu.mem_write(actor + 1292, struct.pack("<f", 1.))
        g.cpu.mem_write(actor + 5088, struct.pack("<ff", 900., 1000.))
        g.put(actor + 10057, 1)
        set_action(1, 0)
        press(0)
        set_action(16, 0x8006)
        g.run(WEAPON_DISPATCH, actor)
        assert tick(frame=55, end=55) == loop
        g.run(WEAPON_DISPATCH, actor)
        rate(1.15, 0.)
        fuel = meter()[0]
        milestones = {24: 1.15, 48: 1.05, 60: 1., 84: .90, 102: .70625, 120: .55}
        previous = value(5296) * stride(0.)
        frame = 0.
        for f in range(step, 121, step):
            frame += step * value(5296)
            if frame >= 138:
                frame -= 23
            assert tick(frame=frame, end=138) == loop
            assert g.half(actor + 1204) == 1026
            travel = value(5296) * stride()
            assert travel <= previous + 1e-6
            previous = travel
            if f in milestones:
                rate(milestones[f])
        assert meter()[0] == fuel and value(5088) == 900.
        for _ in range(12 // step):
            assert tick(frame=120, end=138) == loop
        rate(.55)
        assert abs(value(5296) - .85 * .55 / .60 * (1.1 if full else 1.)) < .001
        remaining = value(5088)
        assert 0 < remaining < 900., (step, remaining)
        if step == 1:
            reference = remaining
        else:
            assert abs(reference - remaining) < .01, (reference, remaining)
        # A climb cannot be used to refresh speed.
        set_action(2, 30)
        g.cpu.mem_write(actor + 9480, struct.pack("<H2xH", 1, 137))
        assert tick() == loop
        g.run(WEAPON_DISPATCH, actor)
        rate(.55, 120.)
        for _ in range(32 // step):
            assert tick(0x40) == loop
        assert tick() == loop
        rate(.55)
        fuel = meter()[0]
        assert tick(0x40) == loop
        remaining = value(5088)
        assert tick() == pivot
        assert value(5088) == remaining and meter()[0] == fuel - (0 if full else 4)
        g.put(actor + 11072, 0)
        g.run(WEAPON_DISPATCH, actor)
        assert value(11072) >= 18
        assert tick(frame=60, end=60) == loop
        g.run(WEAPON_DISPATCH, actor)
        rate(1.15, 0.)
        for _ in range(120 // step):
            assert tick() == loop
        assert value(5088) == remaining
        g.cpu.mem_write(actor + 5088, struct.pack("<f", .01))
        assert tick() == brake, (value(5088), g.half(actor + 9482))
    g.cpu.mem_write(actor + 5088, saved)
    g.stub(0x2A5CE4, lambda *_: 0)
    set_action(1, 0)
    press(0)
    print("XR speed curve, GU stamina, brake, R tap, long hold, climb at 30/60 Hz passed, Full Accel:", full)


def verify_jet_dash(g, actor, set_action, press, meter):
    def tick(frame, held, strength=100, end=100):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, end))
        press(held, strength=strength)
        return g.half(actor + 9478), g.half(actor + 9482)

    def clip(expected):
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 1204) == expected, (expected, g.half(actor + 1204))

    g.put(actor + 10057, 1)
    for held in (0, 0x40):
        for state, first in (((1, 0), 0), ((1, 6), 26), ((16, 0x8001), 64)):
            set_action(1, 0)
            press(0)
            set_action(*state)
            if state[0] == 16:
                clip(1402)
            for strength in (0, 100, 0):
                assert tick(max(0, first - 4), held, strength) == state
            fuel = meter()[0]
            if first:
                assert tick(first - 2, held) == state
            assert tick(first, held) == (16, 0x8006), (held, state, g.half(actor + 9482))
            assert fuel - meter()[0] in (3, 4)  # Passive refill can cross a HUD rounding boundary.
            clip(1025)
            assert tick(55, held, end=55) == (16, 0x8007)
            clip(1026)
            rate, = struct.unpack("<f", g.cpu.mem_read(actor + 5296, 4))
            assert abs(rate * 1.1 - .85 * 1.15) < .001, rate
            before = meter()
            for frame in range(0, 64, 2):
                assert tick(frame % 23, held, end=23) == (16, 0x8007)
            assert meter() == before, (held, before, meter())
            assert tick(18, 0) == (16, 0x8007)
            if state == (1, 0):
                assert tick(19, 0x40) == (16, 0x8007)
                assert tick(20, 0) == (16, 0x8019)
                clip(1412)
            else:
                assert tick(20, 0x20) == (16, 0x8009)
                clip(1406)
                assert tick(54, 0, strength=0, end=115) == (16, 0x8009)
    # Follow a real dash X with a new chord.
    assert tick(56, 0x120, strength=0, end=115) == (16, 0x8009)
    assert tick(58, 0x120, strength=0, end=115) == (16, 0x800b)
    clip(1415)
    set_action(1, 0)
    press(0)
    print("XR double flick with and without R from idle, roll and X2, dash gauges, R pivot and X passed")


def verify_dash_routes(g, actor, set_action, press, meter, changes, attack, contact):
    from verify_climbing import command_rows, install_commands

    def state():
        return g.half(actor + 9478), g.half(actor + 9482)

    def tick(f, keys=0, strength=0):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", f, 115.))
        press(keys, strength=strength, elapsed=step)
        return state()

    def ready():
        g.cpu.mem_write(actor + 9477, b"\0")
        attack(0x20, 0, 1401)
        for _ in range(4):
            g.run(contact, actor, 18, 0x3F800000, 0)
        set_action(1, 0)
        press(0)
        assert meter()[0] == 100

    for step in (1, 2):
        for slot, gate in ((27, 48), (26, 54)):
            ready()
            set_action(16, 0x8000 + slot)
            g.run(WEAPON_DISPATCH, actor)
            before = len(changes)
            for f in range(step, gate, step):
                tick(f, 0x60 if f == gate - 6 else 0)
                assert len(changes) == before, (slot, f, changes[-1])
            tick(gate)
            assert changes[before:] == [(16, 0x8000 + slot)], (slot, step, changes[before:])
            assert meter()[0] == 90, meter()
            g.put(actor + 11072, 0)
            g.run(WEAPON_DISPATCH, actor)
            assert g.get(actor + 11072)
            g.put(actor + 11072, 0)
            for f in range(step, gate + 7, step):
                tick(f, 0x60 if f >= gate - 6 else 0)
            assert len(changes) == before + 1 and meter()[0] >= 90 and not g.get(actor + 11072)
            tick(gate + 8)
            assert tick(gate + 10, 0x100) == (16, 0x8010 if slot == 26 else 0x8005)
    print("XR two dash slashes, early input, third blocked, follow-up A at 30/60 Hz passed")

    ready()
    table = 0x2E9B7C
    g.cpu.hook_del(g.traps.pop(table))
    old = g.get(actor + 9456)
    install_commands(g, actor, 9456, 2000, command_rows("w08_m0.arc", ((2000, 0),)))
    for source in (6, 22, 25, 7):
        set_action(16, 0x8000 + source)
        g.run(WEAPON_DISPATCH, actor)
        bound = g.get(actor + 9384)
        assert g.get(actor + 9388) == 2000 and bound, (source, bound, g.get(actor + 9388))
        slots = set()
        for i in range(g.get(bound + 8)):
            entry = g.get(g.get(bound + 20) + i * 4)
            row = g.get(entry + 8) + 100
            slots.add((g.half(row), g.half(row + 2)))
        assert slots == {(1, 137), (1, 138), (1, 139)}, slots
    g.put(actor + 9456, old)
    g.put(actor + 9384, 0)
    g.stub(table, lambda *_: 0)
    print("XR jet run binds only GU drawn climb commands 137-139")
    loop = (16, 0x8007)
    for slot in (137, 138, 139):
        for strength in (0, 100):
            set_action(*loop)
            g.run(WEAPON_DISPATCH, actor)
            fuel = meter()[0]
            set_action(2, 30)
            g.cpu.mem_write(actor + 9480, struct.pack("<H2xH", 1, slot))
            result = tick(2, strength=strength)
            assert (result == loop if strength else result[0] != 16), (slot, strength, result)
            assert meter()[0] >= fuel
    for keys, target, cost in ((0, 0, 0), (0x20, 15, 0), (0x100, 16, 30), (0x60, 26, 10)):
        ready()
        set_action(*loop)
        g.run(WEAPON_DISPATCH, actor)
        g.cpu.mem_write(actor + 9477, b"\2")
        assert tick(4, strength=100) == (4, 14), state()
        if keys:
            assert tick(6, keys, 100) == (16, 0x8000 + target), (keys, state())
            assert meter()[0] == 100 - cost
            g.run(WEAPON_DISPATCH, actor)
            assert g.half(actor + 1204) == {15: 1407, 16: 1409, 26: 1451}[target]
        else:
            g.cpu.mem_write(actor + 9477, b"\0")
            set_action(4, 3)
            tick(6, strength=100)
            set_action(1, 0)
            assert tick(8, strength=100) == loop
    ready()
    set_action(*loop)
    g.run(WEAPON_DISPATCH, actor)
    g.cpu.mem_write(actor + 9477, b"\2")
    assert tick(4, strength=100) == (4, 14)
    g.cpu.mem_write(actor + 9477, b"\0")
    # The fixture has no scene for GU's stock damage animation.
    g.stub(0x2B99D4, lambda *_: 0)
    set_action(64, 6)
    tick(6, strength=100)
    g.cpu.hook_del(g.traps.pop(0x2B99D4))
    set_action(1, 0)
    g.cpu.mem_write(actor + 9480, struct.pack("<H2xH", 64, 6))
    assert tick(8, strength=100) != loop
    ready()
    print("XR climb resume, release, interruption, drop and airborne X/A/R+X passed")


def verify_dash_sheathe(g, actor, set_action, press, meter, socket):
    def tick(frame, held=0, strength=100, end=23):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, end))
        press(held, strength=strength, elapsed=step)
        return g.half(actor + 9478), g.half(actor + 9482)

    loop, brake = (16, 0x8007), (16, 0x8008)
    stopped = []
    g.stub(0x32A400, lambda unit, immediate, *_: stopped.append((unit, immediate)))
    for step in (1, 2):
        set_action(1, 0)
        g.put(actor + 10057, 1)
        press(0)
        set_action(*loop)
        assert tick(0) == loop
        assert tick(2, 0x50) == loop  # R+Y
        assert tick(3) == loop
        assert tick(4, 0x210) == loop  # ZL+Y belongs to Hunter Arts.
        assert tick(6) == loop
        for elapsed in range(step, 7, step):
            assert tick(6 + elapsed, strength=0) == (loop if elapsed < 6 else brake)
        assert tick(0, strength=0, end=61) == brake and g.half(actor + 1204) == 1027
        for frame in (4, 24, 58):
            assert tick(frame, 0x10, 0, 61) == brake
            assert not g.half(actor + 5108) & 0x10
            assert tick(frame + 1, 0, 0, 61) == brake
        assert tick(61, 0x10, 0, 61) == (1, 0) and g.get(actor + 10057) & 1
        press(0)

    # Restore the retail command resolver and drawn flag setter for the handoff.
    for pc in (0x2E9D54, 0x2A2560):
        g.cpu.hook_del(g.traps.pop(pc))
    vt = g.get(actor)
    idle = g.get(vt + 792)
    motions, result = [], g.alloc(40)
    g.stub(0x281998, lambda _, request, *_args: motions.append(request) or 1)
    for step in (1, 2):
        g.put(actor + 10057, 1)
        set_action(*loop)
        if step == 2:
            assert tick(0) == loop and g.half(actor + 1204) == 1026
        fuel = meter()[0]
        stopped.clear()
        assert tick(0 if step == 1 else 8, 0x10) == (1, 3)
        assert meter()[0] == fuel and stopped and stopped[-1][1] == 1
        g.put(vt + 792, 0x2CBFCC)
        press(0)
        assert motions == [5009] and not g.get(actor + 10057) & 1
        packed = g.run(ENCODE, actor, motions.pop())
        assert packed == g.run(ENCODE, actor, 0x10000 | 1009)
        g.cpu.mem_write(actor + 1204, struct.pack("<H", packed))
        g.put(actor + 1268, 0)
        for frame, joint in ((51, 8), (52, 1), (80, 1)):
            g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 80))
            g.run(socket, result, actor, 5009, 0, 0, 0)
            assert g.get(result) == joint
        for previous in (80 - step, 80):
            g.cpu.mem_write(actor + 1206, b"\x02")
            g.cpu.mem_write(actor + 1276, struct.pack("<f", previous))
            assert tick(80, 0, 0, 80) == (1, 0 if previous == 80 else 3)
        g.put(vt + 792, idle)
    print("XR dash Y enters GU moving sheathe, switches to back and exits. Brake ignores Y at 30/60 Hz")


def verify_spin(g, actor, set_action, press, attack, meter, contact, changes, pad):
    rxa = 0x160

    def state():
        return g.half(actor + 9478), g.half(actor + 9482)

    def tick(frame, keys, *, elapsed=2.):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 310.))
        press(keys, elapsed=elapsed, strength=100 if state() == (16, 0x8007) else 0)
        return state()

    def ready():
        attack(0x20, 0, 1401)
        for _ in range(4):
            g.run(contact, actor, 18, 0x3F800000, 0)
        assert meter()[0] == 100
        set_action(1, 0)
        press(0)

    def start(source):
        ready()
        set_action(16, 0x8000 + source)
        g.run(WEAPON_DISPATCH, actor)
        if source in (3, 20, 21, 22):
            g.cpu.mem_write(actor + 1280, struct.pack("<ff", 23., 23.))
            g.run(WEAPON_DISPATCH, actor)

    def spin(full, fuel=80):
        assert state() == (16, 0x800a) and meter()[0] == fuel, (state(), meter())
        # Supply 20 units of forward root motion. GU integrates the correction.
        g.put(actor + 4076, 0)
        g.cpu.mem_write(actor + 64, struct.pack("<3f", 0., 0., 0.))
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 1204) == 1414
        g.cpu.mem_write(actor + 72, struct.pack("<f", 20.))
        tick(8, 0)
        z, = struct.unpack("<f", g.cpu.mem_read(actor + 72, 4))
        assert abs(z - (20 if full else 10)) < .01, (full, z)

    # Simultaneous and staggered R+X+A, both face-button orders.
    for pair in (None, 0x60, 0x140):
        for elapsed in (1., 2.):
            ready()
            before = len(changes)
            if pair:
                press(pair, elapsed=elapsed)
                pad.dispatch()  # A repeated dispatch must not use up another poll.
                if elapsed == 1.:
                    press(pair, elapsed=elapsed)
                assert len(changes) == before and meter()[0] == 100
            press(rxa, elapsed=elapsed)
            assert changes[before:] == [(16, 0x800a)]
            spin(True)
    # Two hardware polls before dispatch and a quick two-button release.
    ready()
    pad.poll(0x60)
    pad.poll(rxa)
    pad.dispatch()
    spin(True)
    for pair, target in ((0x60, 27), (0x140, 13)):
        ready()
        press(pair)
        assert state() == (1, 0)
        press(0)
        assert state() == (16, 0x8000 + target)
    ready()
    press(0x60)
    set_action(1, 6)
    assert tick(28, 0) == (1, 6)
    ready()
    press(0x200 | rxa)
    assert state() == (1, 0) and meter()[0] == 100
    attack(rxa, 22, 1442, drawn=False)
    for source, first in ((0, 48), (3, 48), (1, 58), (20, 58), (2, 88), (29, 88),
                          (4, 60), (21, 60), (5, 64), (8, 24), (9, 54),
                          (12, 172), (13, 76), (17, 74), (18, 64), (19, 200),
                          (27, 38), (6, 20), (22, 20), (25, 24)):
        start(source)
        current = state()
        assert tick(first - 4, rxa) == current and tick(first - 2, 0) == current, source
        assert meter()[0] == 100
        assert tick(first, 0) == (16, 0x800a), (source, state())
        spin(source in (6, 22, 25))
    ready()
    set_action(1, 6)
    assert tick(24, rxa) == (1, 6)
    assert tick(28, 0) == (16, 0x800a)
    spin(False)

    # A fresh R during either charge, including the first poll and full charge.
    for source in (11, 23):
        ready()
        set_action(16, 0x8000 + source)
        tick(0, rxa, elapsed=1.)
        spin(True, 100)
        start(source)
        current = state()
        assert tick(10, 0x120) == current
        assert tick(12, 0x360) == current  # ZL owns the chord.
        assert tick(14, rxa) == current  # Releasing ZL is not a fresh R.
        assert tick(310, 0x120) == current and g.half(actor + 1204) == 1419
        for f in range(0, 82, 2):
            assert tick(f, 0x120) == current
        tick(82, 0x40)  # R wins over releasing X+A on the same poll.
        spin(True, 100)
    # Spend 70 without advancing passive regen, then pay 30 for a real charge.
    ready()
    for keys in (rxa, rxa, rxa, 0x100):
        press(keys, elapsed=0.)
        set_action(1, 0)
        press(0, elapsed=0.)
    assert meter()[0] == 30, meter()
    for _ in range(4):
        press(0x120)
    assert state() == (16, 0x800b) and meter()[0] == 0, (state(), meter())
    press(rxa)
    spin(True, 0)
    print("XR charge R cancel uses full travel without additional fuel, including at zero")
    set_action(16, 0x8007)
    g.run(WEAPON_DISPATCH, actor)
    for f in range(2, 94, 2):
        assert tick(f, 0x40 if f == 90 else 0) == (16, 0x8007)
    assert meter()[0] < 4
    assert g.half(actor + 1204) == 1026
    assert struct.unpack("<f", g.cpu.mem_read(actor + 5296, 4))[0] * .8 < .85
    print("XR insufficient fuel leaves the decaying dash active")

    # Replay the 1414 playhead at both frame rates and both action speeds.
    # Change the aim between samples, including repeated dispatches in hitstop.
    for pc in (0x27E608, 0x27F5D0):
        g.cpu.hook_del(g.traps.pop(pc))
    aim = None
    g.stub(0x27E608, lambda *_: int(aim is not None))
    g.stub(0x27F5D0, lambda *_: aim or 0)
    def steer(frame, step, strength=100):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 310.))
        press(0, elapsed=step, strength=strength)
        return g.half(actor + 4076)

    g.cpu.mem_write(actor + 5088, struct.pack("<f", 900.))
    for step in (1, 2):
        for sign in (1, -1):
            for source in (6, 22, 7, 25):
                aim = None
                start(source)
                g.put(actor + 4076, 0)
                g.put(actor + 5280, 0)
                if source != 25:
                    aim = (sign * 910) & 0xffff  # just inside five degrees
                    assert steer(1, step) == 0
                    aim = (sign * 911) & 0xffff
                    edge = (sign * min(911, 65536 * step // 240)) & 0xffff
                    assert steer(2, step) == edge
                    assert steer(3, step, 47) == edge
                    expected = 0.
                    for f in range(step, 181, step):
                        aim = (g.half(actor + 4076) + sign * 0x4000) & 0xffff
                        yaw = steer(f + 4, step)
                        for j in range(step):
                            age = f + 2 * step + j + .5 if source == 7 else 0
                            turn = 90 + max(0, min(36, age - 24)) * 30 / 36
                            expected += (turn + max(0, min(60, age - 60)) / 2) / 60
                        error = (yaw - edge) * sign - expected * 65536 / 360
                        assert abs((error + 32768) % 65536 - 32768) < 2, (source, step, f, yaw)
                else:
                    aim = (sign * 0x6000) & 0xffff
                    for f in range(0, 23, step):
                        t = min(1., f / 20.)
                        expected = int(0x4000 * t * t * (3 - 2 * t))
                        yaw = steer(f, step)
                        assert abs(((sign * yaw) & 0xffff) - expected) <= 1, (step, f, yaw)
                        assert steer(f, step) == yaw
        aim = None
        start(25)
        g.put(actor + 4076, 0)
        g.put(actor + 5280, 0)
        assert steer(12, step) == 0
        aim = 0x4000
        assert 0 < steer(12 + step, step) < 0x600 * step
    aim = None
    print("XR dash steering: 90-150 deg/s, five-degree deadzone and smooth R pivot at 30/60 Hz passed")

    # Deliberately oppose camera (+135) and Type 2 stick (-135).
    for fixed in (0, 1):
        for source, keys, target, cap in (
            ("free", rxa, 10, 0x6000), ("roll", rxa, 10, 0x4000),
            (7, 0x100, 10, 0x2aab), (7, rxa, 10, 0x2aab),
            (1, rxa, 10, -0x2000), (11, 0x40, 10, -0x2000),
            (23, 0x40, 10, -0x2000), ("free", 0x60, 27, 0x6000),
            ("roll", 0x60, 27, 0x6000), (1, 0x60, 27, 0x6000),
            ("air", 0, 26, 0x6000), ("draw", 0x60, 9, 0x6000),
            (7, 0x20, 9, -0x2aab),
        ):
            aim = None
            if isinstance(source, int):
                start(source)
                if keys == 0x60:
                    tick(58, keys)
                tick(60 if source == 1 else 2, keys)
            else:
                ready()
                if source == "roll":
                    set_action(1, 6)
                    if keys == 0x60:
                        tick(26, keys)
                    tick(28, keys)
                elif source == "air":
                    set_action(16, 0x801a)
                elif source == "draw":
                    g.put(actor + 10057, 0)
                    press(keys)
                else:
                    press(keys)
                    if keys == 0x60:
                        press(keys)
            assert state() == (16, 0x8000 + target), (source, keys, state())
            for offset in (4076, 5280, 1268):
                g.put(actor + offset, 0)
            g.put(actor + 9536, fixed)
            g.cpu.mem_write(actor + 5132, struct.pack("<H", 0xe000))
            aim = 0x6000
            g.run(WEAPON_DISPATCH, actor)
            aim = None
            for f in range(2, 9, 2):
                g.cpu.mem_write(actor + 1280, struct.pack("<ff", f, 182))
                g.run(WEAPON_DISPATCH, actor)
            yaw = g.half(actor + 4076)
            assert yaw == ((cap if fixed else abs(cap)) & 0xffff), (source, keys, fixed, yaw, cap)
            g.put(actor + 9536, 0)
        # A sweep can reverse into a ground dash slash, or keep its facing on neutral.
        for heading in (0x8000, 0xa000, None):
            aim = None
            start(1)
            tick(58, 0x60)
            assert tick(60, 0x60) == (16, 0x801b)
            g.put(actor + 9536, fixed)
            for offset in (4076, 5280):
                g.put(actor + offset, 0x1000)
            aim = None if heading is None else heading + 0x1000
            g.run(WEAPON_DISPATCH, actor)
            assert g.half(actor + 4076) == (aim if aim is not None else 0x1000)
            g.put(actor + 9536, 0)
        aim = None
    print("XR Type 1/2 camera and attack headings for dash, lunge and spin passed")

    # 1421 retreats along -Z. Every entry aims the counter at the stick,
    # including a buffered follow-up from a roll, sweep or dash.
    for fixed in (0, 1):
        for source in ("free", "walk", "roll", "sweep", "dash"):
            for heading in (0, 0x4000, 0x8000, 0xc000, 0xe800, None):
                aim = None
                if source in ("free", "walk", "roll"):
                    ready()
                    if source == "walk":
                        set_action(2, 30)
                    elif source == "roll":
                        set_action(1, 6)
                else:
                    start(1 if source == "sweep" else 7)
                gate = {"free": 2, "walk": 2, "roll": 22, "sweep": 50, "dash": 2}[source]
                tick(gate - 2, 0x140)
                assert tick(gate, 0x140) == (16, 0x800d), (source, state())
                # Pushing forward while facing forward must not cause a half-turn.
                initial = 0 if heading == 0 else 0x3100
                for offset in (4076, 5280):
                    g.put(actor + offset, initial)
                g.put(actor + 9536, fixed)
                g.cpu.mem_write(actor + 5132, struct.pack("<H", 0xe000))
                aim = heading
                g.run(WEAPON_DISPATCH, actor)
                assert g.half(actor + 1204) == 1421
                expected = initial if heading is None else heading
                assert g.half(actor + 4076) == g.half(actor + 5280) == expected, (
                    fixed, source, heading, g.half(actor + 4076))
                g.put(actor + 9536, 0)
        # R+B keeps the existing capped turn toward the attack direction.
        aim = None
        ready()
        press(0xc0)
        for offset in (4076, 5280):
            g.put(actor + offset, 0)
        g.put(actor + 9536, fixed)
        g.cpu.mem_write(actor + 5132, struct.pack("<H", 0xe000))
        aim = 0x4000
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 1204) == 1021
        assert g.half(actor + 4076) == (0xe800 if fixed else 0x1800)
        g.put(actor + 9536, 0)
    aim = None
    print("XR back-avoid counter aim from idle, walk, roll, sweep and dash, centered stick and jet jump passed")

    limit = 0xAAB
    for step in (1., 2., 1.1, 2.2):
        for half in (False, True):
            aim = None
            if half:
                start(1)
                assert tick(60, rxa) == (16, 0x800a)
            else:
                ready()
                press(rxa)
            g.put(actor + 4076, 0)
            g.put(actor + 5280, 0)
            g.put(actor + 1268, 0)
            opening = 0x2000 if half else 0x4000
            aim = 0x4000
            g.run(WEAPON_DISPATCH, actor)
            assert g.half(actor + 4076) == 0
            for i in range(1, int(72 / step) + 1):
                f = i * step
                if not half:
                    aim = 0x7000
                else:
                    aim = 0xC000 if f < 18 + step else None if 38 <= f < 38 + step else 0x4000
                g.cpu.mem_write(actor + 1280, struct.pack("<ff", f, 182))
                g.run(WEAPON_DISPATCH, actor)
                yaw = g.half(actor + 4076)
                if 0 < f < 6:
                    assert 0 < yaw < opening
                if 6 <= f <= 18:
                    assert yaw == opening
                if 24 <= f <= 38:
                    assert yaw == (opening - limit if half else opening + limit)
                if f >= 44:
                    assert yaw == (opening - limit if half else opening + 2 * limit), (step, half, f, yaw)
                g.run(WEAPON_DISPATCH, actor)
                assert g.half(actor + 4076) == yaw
    for pc in (0x27E608, 0x27F5D0):
        g.cpu.hook_del(g.traps.pop(pc))
        g.stub(pc, lambda *_: 0)
    print("XR spin steering: opening and two 15-degree samples, reversal, neutral, hitstop and 30/60 Hz passed")

    for keys in (0x100, rxa):
        start(7)
        tick(2, keys)
        spin(True)
    before = len(changes)
    for f in range(104, 135, 2):
        assert tick(f, rxa) == (16, 0x800a)
    assert len(changes) == before and meter()[0] >= 80
    for source, f in ((1, 74), (20, 103), (2, 96), (5, 76), (6, 22), (7, 4), (25, 26)):
        start(source)
        assert tick(f, 0x120) == (16, 0x8000 + source) and meter()[0] == 100, source

    # Completing R+X+A at the uppercut window supersedes buffered X+A.
    start(5)
    for f in range(48, 64, 2):
        assert tick(f, 0x120) == (16, 0x8005)
    assert tick(64, rxa) == (16, 0x800a)
    spin(False)

    # Keep an aerial R+X immediate even when A is also down.
    start(26)
    for f in range(0, 56, 2):
        tick(f, 0)
    tick(60, rxa)
    assert state() == (16, 0x801a) and meter()[0] == 90
    # A new combo supersedes the pending pair. No spin at low fuel and
    # no fallback to the cheaper R+X or R+A.
    start(1)
    assert tick(58, 0x140) == (16, 0x8001)
    tick(60, rxa)
    spin(False)
    for _ in range(3):
        attack(rxa, 10, 1414)
    attack(0x140, 13, 1421)
    set_action(1, 0)
    press(0)
    fuel = meter()[0]
    assert 10 <= fuel < 20, fuel
    press(rxa)
    press(0)
    assert state() == (1, 0) and meter()[0] >= fuel
    set_action(16, 0x800b)
    g.run(WEAPON_DISPATCH, actor)
    assert tick(6, 0x120) == (16, 0x800b)
    assert tick(8, rxa) == (16, 0x800a) and meter()[0] >= fuel
    ready()
    print("XR R+X+A timing, pre-input, dash and cancel distances, no self-chain or X+A fallback passed")


def verify_new_presses(g, actor, set_action, press, attack, meter, contact):
    x, a, xa = 0x20, 0x100, 0x120

    def tick(frame, end, held, expected, *, elapsed=2):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, end))
        press(held, elapsed=elapsed)
        assert g.half(actor + 9482) == 0x8000 + expected, (frame, held, g.half(actor + 9482))

    def clip(expected):
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 1204) == expected, (expected, g.half(actor + 1204))

    def refill():
        attack(x, 0, 1401)
        for _ in range(4):
            g.run(contact, actor, 18, 0x3F800000, 0)
        assert meter()[0] == 100

    # The first A cannot perform the whole chain. A second press can be
    # buffered through the swing, but cannot also pay for a charge.
    refill()
    attack(a, 4, 1404)
    for f in range(0, 88, 2):
        tick(f, 191, a, 4)
    assert meter()[0] >= 90
    tick(88, 191, 0, 4)
    tick(90, 191, a, 5)
    clip(1405)
    fuel = meter()[0]
    for f in range(0, 88, 2):
        tick(f, 177, a, 5)
    assert meter()[0] >= fuel
    tick(88, 177, 0, 5)
    # Even a new long A cannot charge. The X+A timer starts with the chord.
    for f in range(90, 108, 2):
        tick(f, 177, a, 5)
    tick(108, 177, 0, 5)
    for f in range(110, 121):
        tick(f, 177, xa, 5, elapsed=1)
    tick(121, 177, xa, 23, elapsed=1)
    clip(1418)
    tick(60, 60, xa, 23)
    for f in range(0, 24, 2):
        tick(f, 60, xa, 23)
    tick(24, 60, a, 23)
    tick(26, 60, 0, 12)
    clip(1420)

    # A tap during the draw opener and a long re-press during the
    # uppercut can both precede their windows.
    refill()
    attack(xa, 21, 1441, drawn=False)
    tick(23, 23, a, 21)
    assert g.half(actor + 1204) == 1404
    tick(42, 191, 0, 21)
    tick(44, 191, a, 21)
    for f in range(46, 60, 2):
        tick(f, 191, 0, 21)
    tick(60, 191, 0, 5)
    # Press again on the first dispatch of the uppercut and keep holding.
    press(xa)
    assert g.half(actor + 1204) == 1405
    for f in range(0, 64, 2):
        tick(f, 177, xa, 5)
    tick(64, 177, xa, 23)
    clip(1418)

    # A fresh held A during the first swing survives the tap buffer,
    # but cannot continue through the next move.
    refill()
    attack(a, 4, 1404)
    tick(14, 191, 0, 4)
    for f in range(16, 60, 2):
        tick(f, 191, a, 4)
    tick(60, 191, a, 5)
    clip(1405)
    tick(64, 177, a, 5)

    # Holding A through X3 -> uppercut is also a single command.
    refill()
    set_action(16, 0x8002)
    clip(1403)
    tick(80, 185, 0, 2)
    tick(82, 185, a, 2)
    tick(88, 185, a, 5)
    clip(1405)
    for f in range(50, 76, 2):
        tick(f, 177, a, 5)
    # Completing a fresh chord after the uppercut starts counts once.
    for f in range(76, 86, 2):
        tick(f, 177, xa, 5)
    tick(86, 177, xa, 23)
    clip(1418)
    print("XR fresh A per step, uppercut X+A pre-input and 12-frame hold at 30/60 Hz passed")

    refill()
    attack(0x60, 9, 1406, drawn=False)
    for f in range(20, 58, 2):
        tick(f, 115, xa, 9)
    assert meter()[0] == 100
    tick(58, 115, xa, 11)
    assert meter()[0] == 70
    clip(1415)
    tick(10, 69, 0x920, 11)  # ZR remains the finisher modifier.
    tick(69, 69, xa, 11)
    assert g.half(actor + 1204) == 1419
    for f in range(0, 32, 2):
        tick(f, 58, xa, 11)
    selector = g.run(0x65F8EC)
    assert selector == 0x400
    tick(32, 58, xa | selector, 11)
    g.put(actor + 10096, 1)
    tick(34, 58, selector, 11)
    tick(36, 58, selector | x, 11)
    g.put(actor + 10096, 0)
    tick(38, 58, x, 11)
    tick(40, 58, 0, 12)
    clip(1420)

    # Check both sides of the closing boundary, early release and fuel.
    for f in (72, 72.1, 95, 60):
        attack(0x60, 9, 1406, drawn=False)
        tick(50, 115, xa, 9)
        tick(57, 115, 0, 9)
        tick(58, 115, 0, 9)
        tick(f, 115, xa, 11 if f <= 72 else 9)
    assert meter()[0] < 25
    attack(0x60, 9, 1406, drawn=False)
    fuel = meter()[0]
    for f in range(58, 74, 2):
        tick(f, 115, xa, 9)
    assert meter()[0] >= fuel
    set_action(16, 0x8005)
    clip(1405)
    tick(48, 177, 0, 5)
    assert meter()[0] < 30
    for f in range(50, 78, 2):
        tick(f, 177, xa, 5)
    assert meter()[0] >= fuel
    refill()
    attack(0x60, 9, 1406, drawn=False)
    for f in range(74, 115, 2):
        tick(f, 115, xa, 9)
    g.cpu.mem_write(actor + 1280, struct.pack("<ff", 115., 115.))
    for _ in range(6):
        press(xa)
        assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
    print("XR lunge X+A 58–72, sustained pre-input, release, low fuel and late holds passed")


def verify_x_chain(g, actor, set_action, press, meter, contact):
    def tick(frame, end, held=0):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, end))
        press(held)
        return g.half(actor + 9478), g.half(actor + 9482)

    def start(state):
        set_action(1, 0)
        g.put(actor + 10057, 1)
        press(0)
        set_action(16, 0x8000 + state)
        g.run(WEAPON_DISPATCH, actor)
        if state in (3, 20, 21):
            tick(23., 23.)
        assert g.half(actor + 1204) == {0: 1401, 3: 1401, 1: 1402, 20: 1402, 2: 1403,
                                       4: 1404, 21: 1404,
                                       5: 1405, 9: 1406, 12: 1420, 26: 1451, 27: 1453}[state]

    for state, first in ((0, 48), (3, 48), (1, 136), (20, 136), (2, 88), (9, 54), (5, 64)):
        start(state)
        fuel = meter()[0]
        assert fuel >= 30
        for frame in range(first - 16, first + 6, 2):
            assert tick(frame, 200, 0x20) == (16, 0x8000 + state), (state, frame)
        assert meter()[0] >= fuel

    for remaining in (0, 0x20, 0x100):
        start(5)
        fuel = meter()[0]
        for frame in range(48, 64, 2):
            assert tick(frame, 177, 0x120) == (16, 0x8005)
        assert tick(64, 177, remaining) == (16, 0x8005)
        assert meter()[0] >= fuel

    start(5)
    for frame in range(48, 64, 2):
        assert tick(frame, 177, 0x120) == (16, 0x8005)
    fuel = meter()[0]
    assert tick(64, 177, 0x120) == (16, 0x8017)
    assert fuel - meter()[0] == 30
    g.run(WEAPON_DISPATCH, actor)
    assert g.half(actor + 1204) == 1418
    assert abs(struct.unpack("<f", g.cpu.mem_read(actor + 5296, 4))[0] - 1.2) < .001
    tick(60, 60, 0x120)
    assert g.half(actor + 1204) == 1419
    for frame in range(0, 40, 2):
        assert tick(frame, 60, 0x120) == (16, 0x8017)
    assert tick(40, 60, 0x520) == (16, 0x8017)
    assert tick(42, 60, 0x20) == (16, 0x8017)
    assert tick(44, 60) == (16, 0x800c)

    set_action(1, 0)
    press(0)
    for _ in range(4):
        press(0x120)
    assert g.half(actor + 9482) == 0x800b
    g.run(WEAPON_DISPATCH, actor)
    assert g.half(actor + 1204) == 1415
    start(0)
    for _ in range(4):
        g.run(contact, actor, 18, 0x3F800000, 0)
    print("XR held X blocked, uppercut X+A charge at frame 64 and neutral X+A charge passed")

    for state in (0, 3):
        for frame in (46, 54, 90):
            start(state)
            fuel = meter()[0]
            for f, button in ((frame, 0x100), (frame + 2, 0)):
                assert tick(f, 107, button) == (16, 0x8000 + state), (state, f)
            assert meter()[0] >= fuel
    for frame in (86, 110, 181):
        start(2)
        assert tick(frame, 185, 0x20) == (16, 0x8002)
        assert tick(frame + 2, 185) == (16, 0x8002)
        assert tick(185, 185) == (1, 0)
    start(2)
    assert tick(96, 185, 0x120) == (16, 0x8002)
    start(2)
    assert tick(88, 185, 0x100) == (16, 0x8005)
    for frame in (56, 88, 150):
        start(5)
        assert tick(frame, 177, 0x20) == (16, 0x8005)
        assert tick(max(88, frame + 2), 177) == (16, 0x8005)
        assert tick(177, 177) == (1, 0)
    start(5)
    assert tick(76, 177, 0x120) == (16, 0x8005)
    print("XR rising slash ignores early and late X, X+A no longer spins")
    print("XR plain A blocked after both vertical openers, X3 to rising slash passed")

    for state in (4, 21):
        current = (16, 0x8000 + state)
        for first, release in ((52, 54), (68, 70), (78, 80), (89, 91)):
            start(state)
            fuel = meter()[0]
            assert tick(first, 191, 0x20) == current
            if release < 70:
                assert tick(release, 191) == current
            assert tick(max(70, release), 191) == (16, 0x801c)
            g.run(WEAPON_DISPATCH, actor)
            assert g.half(actor + 1204) == 1454 and meter()[0] >= fuel
            assert tick(42, 44) == (16, 0x801c)
            assert tick(44, 44) == (16, 0x801c)
            assert g.half(actor + 1204) == 1402
            chain = 58 if first < 70 else 84
            assert tick(chain - 2, 152, 0x20) == (16, 0x801c)
            assert tick(chain, 152) == (16, 0x8002 if chain == 58 else 0x801d)
        start(state)
        assert tick(90, 191, 0x20) == current
        assert tick(92, 191) == current
        for first in (120, 121, 179, 181, 189):
            start(state)
            fuel = meter()[0]
            assert tick(first, 191, 0x20) == current
            for frame in range(first + 2, 191, 2):
                assert tick(frame, 191) == current
            assert tick(191, 191) == ((16, 0x8000) if first >= 181 else (1, 0))
            assert meter()[0] >= fuel
        start(state)
        assert tick(189, 191, 0x20) == current
        assert tick(191, 191, 0x20) == (1, 0)
    print("XR standing/draw burst -> turn -> sweep -> slam, cutoff and late X restart passed")

    for state, end, first, cutoff, target in (
        (0, 107, 48, 72, 1), (3, 107, 48, 72, 1),
        (1, 153, 58, 88, 2), (20, 153, 58, 88, 2),
    ):
        current = (16, 0x8000 + state)
        blends = {first: 4., cutoff - 1: 8.}
        if target == 2:
            # Keep the old transition ramp and cover the extended X2 window.
            blends.update({73: 4., 74: 4., 78: 6., 82: 8., 84: 8., 87.75: 8.})
        for release in (*blends, first + 18, cutoff - 2, cutoff, end - 18):
            start(state)
            assert tick(release - 2, end, 0x20) == current
            branch = 29 if target == 2 and release >= 74 else target
            expected = (16, 0x8000 + branch) if release < cutoff else current
            assert tick(release, end) == expected, (state, release)
            if release in blends:
                g.run(WEAPON_DISPATCH, actor)
                if target == 2:
                    assert g.half(actor + 1204) == (1455 if branch == 29 else 1403)
                blend, = struct.unpack("<f", g.cpu.mem_read(actor + 4340, 4))
                assert blend == blends[release], (state, release, blend)
        for age in (8, 14):
            start(state)
            assert tick(end - age, end, 0x20) == current
            for frame in range(end - age + 2, end, 2):
                assert tick(frame, end) == current
            assert tick(end, end) == ((16, 0x8000) if age == 8 else (1, 0)), (state, age)
    start(27)
    for frame in (38, 73, 95, 114):
        assert tick(frame, 115) == (16, 0x801b)
    assert tick(115, 115) == (1, 0)
    # Start at the cap so passive regen cannot round up during the cost check.
    start(0)
    for _ in range(4):
        g.run(contact, actor, 18, 0x3F800000, 0)
    assert meter()[0] == 100
    for button, opener, cost in ((0x20, 0, 0), (0x100, 4, 10)):
        start(12)
        fuel = meter()[0]
        assert fuel >= 20
        for frame in (170, 172, 210, 260):
            assert tick(frame, 277, button) == (16, 0x800c)
            assert tick(frame + 2, 277) == (16, 0x800c)
        assert meter()[0] >= fuel
        for age in (14, 8):
            start(12)
            assert tick(277 - age, 277, button) == (16, 0x800c)
            for frame in range(279 - age, 277, 2):
                assert tick(frame, 277) == (16, 0x800c)
            fuel = meter()[0]
            assert tick(277, 277) == ((16, 0x8000 + opener) if age == 8 else (1, 0))
            assert fuel - meter()[0] == (cost if age == 8 else 0), (button, age, fuel, meter())
    start(12)
    assert tick(172, 277, 0x50) == (16, 0x800c)
    tick(174, 277)
    assert tick(176, 277, 0x60) == (16, 0x800c)
    assert tick(178, 277) == (16, 0x801b)
    start(0)
    g.run(contact, actor, 18, 0x3F800000, 0)
    start(26)
    for frame in range(0, 56, 2):
        tick(frame, 77)
    fuel = meter()[0]
    assert fuel == 100
    tick(56, 77, 0x50)
    tick(58, 77)
    assert meter()[0] >= fuel
    fuel = meter()[0]
    tick(60, 77, 0x60)
    assert fuel - meter()[0] == 10, (fuel, meter())
    start(0)
    for _ in range(3):
        g.run(contact, actor, 18, 0x3F800000, 0)
    print("XR finisher recovery, buffered openers and exclusive R+X dash passed")
    print("XR X chain cutoffs, buffered follow-ups and fresh starts passed")


def verify_protection(g, actor, set_action):
    # Let GU 2A69DC resolve Evasion from GU's skill IDs. Use the registered
    # guard hooks and the live GU evade predicate, with no stock shield.
    skill = 0
    g.cpu.hook_del(g.traps.pop(0x2864C4))
    g.stub(0x2864C4, lambda _, query, *_args: int(query == skill or (skill == 95 and query == 167)))
    g.stub(g.originals[0x2F2BA0], lambda *_: 0)
    g.stub(0x2F4A2C, lambda *_: 30)
    damage, special = g.alloc(4), g.alloc(4)

    def timers():
        return tuple(struct.unpack("<f", g.cpu.mem_read(actor + off, 4))[0]
                     for off in (11072, 5292, 10288))

    def start(state, evade=0, push=0):
        set_action(16, 0x8000 + state)
        g.put(actor + 10057, 1)
        for off, value in ((11072, evade), (5292, push), (10288, 0)):
            g.cpu.mem_write(actor + off, struct.pack("<f", value))
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", 0, 310))
        g.run(WEAPON_DISPATCH, actor)

    for skill, bonus in ((0, 0), (164, 10), (163, 20)):
        for state, base, push, armor in (
                (25, 18, 25, 16), (13, 28, 37, 0), (14, 18, 18, 32),
                (26, 18, 22, 16), (27, 18, 22, 16), (16, 18, 0, 16),
                (10, 18, 72, 16), (18, 30, 0, 16), (19, 0, 145, 16),
                (17, 0, 0, 16), (12, 0, 0, 16), (9, 0, 0, 70), (8, 0, 0, 0)):
            start(state)
            expected = base + bonus if state in (25, 13, 14, 26, 27, 16, 10) else base
            assert timers() == (expected, push, armor), (state, skill, timers())
            assert g.run(0x2A680C, actor) == bool(expected)
    skill = 95
    g.put(actor + 10100, 50)
    g.put(actor + 10104, 100)
    g.put(actor + 10704, 0)
    for state in (13, 14, 25, 26, 27, 16, 10, 18, 19, 17, 12):
        g.put(actor + 10464, 1)
        g.put(actor + 10472, 6)
        g.put(actor + 10592, 1)
        g.put(actor + 10600, 0)
        g.put(actor + 10704, 0)
        start(state)
        evade = state in (13, 14, 25, 26, 27, 16, 10)
        for _ in range(2):
            assert g.get(actor + 10704) == (7 if evade else 0), (state, g.get(actor + 10704))
            assert g.get(actor + 10472) == (5 if evade else 6), (state, g.get(actor + 10472))
            assert g.get(actor + 10600) == (30 if evade else 0), (state, g.get(actor + 10600))
            g.run(WEAPON_DISPATCH, actor)
    for offset in (10464, 10472, 10592, 10600, 10704):
        g.put(actor + offset, 0)
    for state in (13, 14, 25, 26, 27):
        start(state)
    assert g.get(actor + 10704) == 0 and g.get(actor + 10100) == 55
    print("XR seven evasive entries count once, GU Bladescale restores 5 sharpness, fire and blast recovery passed")
    skill = 0
    start(10, 60, 100)
    assert timers()[:2] == (60, 100)
    g.cpu.mem_write(actor + 1280, struct.pack("<f", 38.))
    assert g.run(0x2F2BA0, actor, 0) == 0  # invulnerability takes precedence
    for state, frames in ((10, (46,)), (13, (16, 24)), (12, (45, 80, 112))):
        start(state)
        g.put(actor + 11072, 0)
        g.put(actor + 5292, 0)
        for f in frames:
            g.cpu.mem_write(actor + 1280, struct.pack("<f", f))
            g.run(WEAPON_DISPATCH, actor)
            assert timers()[:2] == (0, 0), (state, f, timers())

    for state, first, end, chip in ((10, 18, 88, 50), (17, 0, 20, 50),
                                    (12, 0, 165, 20), (19, 0, 145, 20)):
        start(state)
        g.put(actor + 11072, 0)
        g.put(actor + 12820, 0)
        g.put(actor + 12828, 0)
        for f in (first - .1, first, end - .1, end):
            g.cpu.mem_write(actor + 1280, struct.pack("<f", f))
            for angle in (0, 0x8000):
                assert g.run(0x2F2BA0, actor, angle) == (first <= f < end), (state, f)
        g.cpu.mem_write(actor + 1280, struct.pack("<f", first))
        g.put(actor + 12824, 0x8000)
        for flags, skill, allowed in ((0x100, 0, False), (0x20, 0, False), (0x20, 171, True), (0, 0, True)):
            g.put(actor + 12820, flags)
            assert g.run(0x2F2BA0, actor, 0x8000) == allowed
            for incoming, expected in ((100, chip), (1, 1), (0, 0)):
                g.put(damage, incoming)
                g.put(special, 1)
                stamina = g.get(actor + 5088)
                assert g.run(0x2F0670, actor, 0, damage, special) == allowed
                assert g.get(damage) == (expected if allowed else incoming)
                assert g.get(actor + 5088) == stamina and g.half(actor + 9482) == 0x8000 + state
    for pc in (g.originals[0x2F2BA0], 0x2F4A2C, 0x2864C4):
        g.cpu.hook_del(g.traps.pop(pc))
    g.stub(0x2864C4, lambda *_: 0)
    for off in (11072, 5292, 10288, 12824):
        g.put(actor + off, 0)
    set_action(1, 0)
    print("XR Evasion, fixed push clocks, no refresh, four armor windows and Guard Up passed")


def verify_battle(g, callbacks, arc):
    desc = callbacks["WeaponRegistryV9"]
    assert g.get(desc) == 18 and g.get(desc + 4) == 0x10012
    # Style.actions keeps the later network slots intact and retires 24.
    assert g.get(desc + 28) == 0x3effffff
    owner = g.get(desc + 20)
    assert bytes(g.cpu.mem_read(g.get(owner + 8), 4)) == b"MHXR"
    assert g.get(owner + 12) == 18 and g.get(owner + 24)
    manager, actor, vt = (g.alloc(n) for n in (40032, 14000, 2224))
    g.put(0x1885B58, manager)
    g.put(manager + 28, actor)
    g.cpu.mem_write(vt, bytes(g.cpu.mem_read(0x174D838, 2224)))
    g.put(actor, vt)
    g.put(actor + 240, g.alloc(128))
    g.put(actor + 5060, manager + 124)
    g.put(actor + 5068, 1)
    g.put(actor + 5078, 100)
    g.put(actor + 5104, 1)
    g.put(actor + 10068, 3)
    g.stub(0x65FA04, lambda *_: 0x800)
    set_action = setup_controller(g, actor)
    for addr in (0x3F8398, 0x2A8B34, 0x27D5C4, 0x3A5ED0, 0x5584A0, 0x27FE18, 0x27DB78, 0x887648, 0x887660):
        g.stub(addr, lambda *_: 0)
    idle = g.alloc(4)
    g.put(vt + 792, idle)
    g.stub(idle, lambda *_: 0)
    g.put(0x188C670, g.alloc(27704))
    clock = g.alloc(128)
    g.put(0x2126764, clock)
    g.cpu.mem_write(clock + 104, struct.pack("<f", 2.))
    changes = []

    def change(_, group, slot, flags):
        changes.append((group, slot))
        set_action(group, slot)
        return 1

    g.stub(g.originals[CHANGE_ACTION], change)
    g.stub(0x2B6E94, lambda *_: set_action(1, 0))
    g.stub(0x2B6E5C, lambda *_: set_action(1, 0))
    g.stub(0x13EFD7C, lambda dst, size, *_: g.cpu.mem_write(dst, bytes(size)))
    g.stub(g.originals[INIT_HUNTER], lambda *_: 7)
    set_action(1, 0)
    hits, sounds, shapes = preload(g, actor, arc)
    verify_recovery_poses(arc, g, actor, g.get(callbacks["WeaponPartMotion"] + 12))
    pad = NativePad(g, actor)
    sample = g.alloc(400)

    def meter():
        g.run(callbacks["WeaponMeter"], sample, actor)
        return g.half(sample), g.cpu.mem_read(sample + 8, 1)[0]

    def hud_frames():
        # GU ARM32 Meter.sprites: fuel, crystal, inner arc, outer arc, accel.
        sprites = [sample + 60 + 24 * slot for slot in range(5)]
        plate = g.get(sprites[0])
        assert plate and all(g.get(at) == plate for at in sprites)
        return tuple(g.half(at + 4) for at in sprites)

    def press(held, **kw):
        pad.poll(held, **kw)
        pad.dispatch()

    def attack(held, state, clip, *, drawn=True):
        set_action(1, 0)
        g.put(actor + 10057, int(drawn))
        press(0)
        press(held)
        if drawn and held in (0x60, 0x140):
            assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
            press(held)
        assert changes[-1:] == [(16, 0x8000 + state)], (changes, g.logs)
        g.run(WEAPON_DISPATCH, actor)
        assert g.half(actor + 1204) == clip, (clip, g.half(actor + 1204))

    def check_sweep_rate(expected):
        for state in (1, 20):
            set_action(1, 0)
            press(0)
            set_action(16, 0x8000 + state)
            g.run(WEAPON_DISPATCH, actor)
            if state == 20:
                g.cpu.mem_write(actor + 1280, struct.pack("<ff", 23., 23.))
                g.run(WEAPON_DISPATCH, actor)
            assert g.half(actor + 1204) == 1402
            # Supply a running layer so both GU rate fields can be checked.
            g.cpu.mem_write(actor + 1292, struct.pack("<f", 1.))
            for frame in (55, 56, 58, 88, 99, 152):
                g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 153))
                g.run(WEAPON_DISPATCH, actor)
                for offset in (5296, 1292):
                    rate, = struct.unpack("<f", g.cpu.mem_read(actor + offset, 4))
                    assert abs(rate - expected) < .001, (state, frame, offset, rate)

    g.put(actor + 10057, 0)
    press(0x100)
    assert not changes
    for elapsed in (1., 2.):
        for group, slot, strength, expected in (
            (1, 0, 0, (1, 1)), (1, 46, 47, (1, 1)),
            (1, 0, 48, (16, 0x8003)), (2, 0, 0, (16, 0x8003)),
            (2, 1, 100, (16, 0x8003)),
        ):
            set_action(group, slot)
            g.put(actor + 10057, 0)
            press(0, elapsed=elapsed)
            before = len(changes)
            press(0x20, strength=strength, elapsed=elapsed)
            state = (g.half(actor + 9478), g.half(actor + 9482))
            assert state == expected, (group, slot, strength, state, changes[before:])
            if expected == (1, 1):
                assert all(group_id != 16 for group_id, _ in changes[before:])
    print("XR standing draw, stick threshold and moving draw slash passed at 30/60 Hz")
    attack(0x20, 0, 1401)
    assert meter() == (100, 0), meter()
    assert hud_frames() in ((25, 53, 58, 60, 64), (26, 53, 58, 60, 64))
    for frame in (23., 24., 25., 26., 26.):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 100.))
        g.run(WEAPON_DISPATCH, actor)
        assert len(hits) == int(frame >= 26.) and len(sounds) == int(frame >= 24.), (frame, hits, sounds)
    assert hits == [(actor, 18, shapes[r"player\hit\xr_ax\melee_1"], 0)]
    assert sounds == [(r"sound\se\pl\xr_ax\weapon", 4096)]
    attack(0x100, 4, 1404)
    assert meter() == (90, 0), meter()
    for _ in range(3):
        g.run(callbacks["IndependentMelee"], actor, 21, 0x3F800000, 0)
    assert meter() == (95, 10), meter()
    assert hud_frames() == (24, 53, 58, 60, 66)
    pause_and_resume(g, actor)
    assert meter() == (95, 10)
    press(0)
    attack(0x140, 13, 1421)
    assert meter()[0] == 91, meter()
    attack(0xC0, 14, 1021)
    attack(0x60, 9, 1406, drawn=False)
    attack(0x60, 27, 1453)
    for frame in (32., 37., 38.):
        g.cpu.mem_write(actor + 1280, struct.pack("<2f", frame, 115.))
        press(0x20 if frame == 37. else 0)
        if frame == 37.:
            assert g.half(actor + 9482) == 0x8000 + 27
    assert g.half(actor + 9482) == 0x8001, changes[-3:]
    set_action(1, 0)
    press(0)
    before = meter()[0]
    press(0x50)
    assert (g.half(actor + 9478), g.half(actor + 9482)) == (1, 0)
    assert meter()[0] >= before
    # Use the registered position codec and contact observer to check the
    # charged state across a takeover, a finisher and an equipment change.
    check_sweep_rate(1.)
    attack(0x100, 4, 1404)
    contact = callbacks["IndependentMelee"]
    before = meter()
    g.run(contact, actor + 4, 21, 0x3F800000, 0)
    assert meter() == before
    for _ in range(27):
        g.run(contact, actor, 21, 0x3F800000, 0)
    assert meter()[1] == 100, meter()
    assert hud_frames() in ((26, 53, 58, 61, 84), (26, 54, 58, 62, 84))
    attack(0x4000, 18, 1422)
    assert meter() == (100, 100)
    assert hud_frames() in ((52, 55, 58, 61, 105), (52, 56, 58, 62, 105))
    position = g.get(callbacks["StylePositionState"])
    assert g.run(position, actor) & 0x200
    verify_boost(g, actor, set_action, press, meter, full=True)
    verify_dash_damage(g, actor, set_action, press, attack, contact, hits, full=True)
    check_sweep_rate(1.1)
    print("XR regular and dash follow-up sweeps retain normal and Full Accel rates through recovery")
    # X+A in the uppercut keeps Full Accel and uses the faster charge.
    set_action(16, 0x8005)
    g.run(WEAPON_DISPATCH, actor)
    for frame in range(54, 65, 2):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 177.))
        press(0x120)
    assert changes[-1] == (16, 0x8017) and g.run(position, actor) & 0x200
    g.run(WEAPON_DISPATCH, actor)
    assert g.half(actor + 1204) == 1418 and meter()[0] == 70
    assert abs(struct.unpack("<f", g.cpu.mem_read(actor + 5296, 4))[0] - 1.32) < .001
    press(0x160)
    assert changes[-1] == (16, 0x800a) and g.run(position, actor) & 0x200
    assert meter()[0] == 70
    g.run(WEAPON_DISPATCH, actor)
    assert g.half(actor + 1204) == 1414
    attack(0x20, 0, 1401)
    for _ in range(2):
        g.run(contact, actor, 18, 0x3F800000, 0)
    # Ground R+X+A costs attack fuel even in Full Accel and leaves the gauge active.
    attack(0x160, 10, 1414)
    assert meter()[0] == 80 and g.run(position, actor) & 0x200
    attack(0x20, 0, 1401)
    g.run(contact, actor, 18, 0x3F800000, 0)
    # A lunge chord charges even during Full Accel. A fresh neutral chord still spins.
    attack(0x60, 9, 1406, drawn=False)
    g.cpu.mem_write(actor + 1280, struct.pack("<ff", 60., 115.))
    press(0x120)
    assert changes[-1] == (16, 0x800b) and g.run(position, actor) & 0x200
    g.run(WEAPON_DISPATCH, actor)
    assert g.half(actor + 1204) == 1415 and meter()[0] == 70
    g.cpu.mem_write(actor + 1280, struct.pack("<ff", 69., 69.))
    press(0x920)
    for frame in range(0, 80, 2):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 90.))
        press(0x920)
        assert g.half(actor + 9482) == 0x800b
    press(0)
    assert changes[-1] == (16, 0x8013)
    attack(0x120, 19, 1452)
    assert meter()[1] == 0 and not g.run(position, actor) & 0x200
    assert hud_frames()[-1] == 64
    print("Plan D HUD: five layers, partial refill, ready, Full Accel and finisher passed")
    attack(0x120, 21, 1441, drawn=False)
    verify_x_chain(g, actor, set_action, press, meter, contact)
    verify_new_presses(g, actor, set_action, press, attack, meter, contact)
    verify_boost(g, actor, set_action, press, meter)
    verify_dash_damage(g, actor, set_action, press, attack, contact, hits)
    verify_jet_dash(g, actor, set_action, press, meter)
    verify_dash_routes(g, actor, set_action, press, meter, changes, attack, contact)
    verify_spin(g, actor, set_action, press, attack, meter, contact, changes, pad)
    verify_protection(g, actor, set_action)
    verify_contacts(g, actor, callbacks, set_action, attack, press, WEAPON_DISPATCH)
    verify_air_landing(g, actor, callbacks, set_action, WEAPON_DISPATCH)
    # The air replay leaves a floor available for the jumping slash.
    set_action(16, 0x800f)
    g.run(WEAPON_DISPATCH, actor)
    g.run(contact, actor, 29, 0x3F800000, 0)
    assert meter()[0] >= 30
    for _ in range(65):
        press(0)
        if g.half(actor + 1204) == 1401:
            break
    assert g.half(actor + 1204) == 1401
    for frame in range(40, 66, 2):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, 107))
        press(0x20)
        assert g.half(actor + 9482) == 0x800f
    verify_followups(g, actor, set_action, WEAPON_DISPATCH, press, meter, contact, hits, sounds)
    verify_dash_sheathe(g, actor, set_action, press, meter, g.get(callbacks["WeaponPartMotion"] + 12))
    set_action(1, 0)
    g.put(actor + 5060, g.alloc(1500))
    press(0)
    assert meter() == (0, 0)
    print("Native interaction, motion banks, X timing, A recovery, suspension, Full Accel and unequip passed")


def replay():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--all-weapons", action="store_true")
    args = parser.parse_args()
    arc, effects = verify_assets()
    elf = (REPO / "mhgu/main.elf").read_bytes()
    saved = json.loads(character_save({}))
    saved["data"]["inventory"] = {"instances": {"1": {"equipment": 4865, "upgrade": 0}}, "equipped": 1, "sets": {}}
    save = json.dumps(saved).encode()
    g, api, _ = load(elf, (PLUGIN, PROVIDER), save)
    verify_manual(g)
    models = [name.encode() for name, kind in arc if kind == KINDS[".mod"] and name.startswith("effect\\xr_ax\\")]
    assert len(models) == 15
    binding_stack(g, [(4, name) for name in models])
    print("XR model particle state restored for all 15 model paths")
    verify_models(g, arc)
    verify_draw_timing(boot(elf, save, ()), arc, effects)
    g, api, callbacks = load(elf, (PROVIDER, PLUGIN), save)
    print("Both SDK orders registered six equipment IDs and 19 levels")
    verify_battle(g, callbacks, arc)
    verify_recovery_tilt(elf)
    verify_trade(elf, save, False)
    verify_trade(elf, save, True)
    if args.all_weapons:
        from verify_weapon_styles import replay_load_order
        replay_load_order(REPO, elf, include_accel_axe=True)


if __name__ == "__main__":
    replay()
