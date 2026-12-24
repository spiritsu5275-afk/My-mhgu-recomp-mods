"""Expand live Accel Axe strikes through GU 1696FC and settle test hits on a neutral target."""

import struct

from damage_target import damage_target


def verify_contacts(g, actor, callbacks, set_action, attack, press, dispatch):
    monster, status, _, _, collision, _ = damage_target(g, 0x174D838)
    g.cpu.mem_write(g.get(actor + 5060) + 800, struct.pack("<h", 100))
    g.cpu.mem_write(actor + 96, struct.pack("<3f", 1., 1., 1.))
    socket = g.get(callbacks["WeaponPartMotion"] + 12)
    result = g.alloc(40)
    blade, other = actor + 12320, actor + 12504
    weapon = g.alloc(1600)
    g.put(actor + 9120, weapon)
    g.put(weapon + 48, actor)
    g.put(weapon + 240, g.alloc(384))

    def rig(owner, points):
        mapping, matrices = g.alloc(256), g.alloc(160 * len(points))
        g.put(owner + 1172, matrices)
        g.put(owner + 1176, mapping)
        g.cpu.mem_write(mapping, bytes([255]) * 256)
        for i, (joint, center) in enumerate(points.items()):
            g.cpu.mem_write(mapping + joint, bytes([i]))
            g.cpu.mem_write(matrices + 16 + 160*i, struct.pack(
                "<16f", 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, *center, 1))
        return matrices

    # Separate the hands far enough that an incorrect hand can never hit by accident.
    rig(actor, {2: (50, 80, 20), 8: (-300, 90, 0), 12: (300, 90, 0)})
    rising_origin = (33., 80., 170.)
    markers = rig(weapon, {4: rising_origin, 5: (-48, 100, 120)})

    def start(state):
        for hit in (blade, other):
            g.run(0x1687A8, hit)
        set_action(16, 0x8000 + state)
        g.put(actor + 10057, 1)
        g.run(dispatch, actor)

    def tick(frame, end=310.):
        g.cpu.mem_write(actor + 1280, struct.pack("<2f", frame, end))
        g.run(dispatch, actor)

    def expand(hit):
        g.put(collision + 10288, 0)
        assert g.run(g.hooks[0x1696FC], hit) == 1
        return struct.unpack("<B3x7f", g.cpu.mem_read(collision + 8240, 32))

    def damage(hit, point):
        g.run(0x9D67C, monster)
        before = g.get(status + 880)
        expand(hit)
        g.cpu.mem_write(collision + 28, struct.pack("<B3x4f", 1, 5., *point))
        g.run(0x16C0C0, collision, hit, monster)
        g.run(0x97DDC, monster)
        return before - g.get(status + 880)

    def handoff(state, clip, first, switch, power, reach):
        start(state)
        if state == 28:
            tick(40, 44)
            assert g.half(blade + 52) == 0xFFFF
            tick(44, 44)
            assert g.half(actor + 1204) == 1402
        if state == 20:
            tick(19., 19.)
        tick(first)
        serial = g.half(blade + 52)
        assert serial != 0xFFFF
        for frame in (first, switch, switch + 1):
            tick(frame)
            g.run(socket, result, actor, 0x10000 | clip, 1, 0, 0)
            joint = g.get(result)
            assert joint == (12 if (frame >= switch) == (clip == 1402) else 8)
            x = 300 if joint == 12 else -300
            volume = expand(blade)
            assert volume[:3] == (2, 125., x) and volume[5] == x + 50 and volume[7] == reach
            assert g.half(blade + 52) == serial
        assert damage(blade, (-x + 50, 90, reach)) == 0
        assert damage(blade, (x + 50, 90, reach)) == power
        if clip == 1405:
            assert expand(other)[:5] == (1, 125., *rising_origin)
            assert damage(other, rising_origin) == (17 if reach == 200 else 19)

    press(0)
    handoff(1, 1402, 35, 36, 21, 200)
    handoff(20, 1402, 35, 36, 21, 200)
    handoff(28, 1402, 35, 36, 21, 200)
    handoff(5, 1405, 16, 28, 24, 200)

    # Both contacts can still be live when GU takes control. Never
    # disable a slot GU has already reassigned to a different strike.
    g.stub(0x2B99D4, lambda *_: 0)
    for reuse in (False, True):
        start(5)
        tick(16)
        tick(28)
        assert all(g.cpu.mem_read(hit + 5, 1)[0] for hit in (blade, other))
        if reuse:
            g.cpu.mem_write(other + 52, struct.pack("<H", g.half(other + 52) + 1))
        set_action(64, 6)
        press(0)
        assert not g.cpu.mem_read(blade + 5, 1)[0]
        assert bool(g.cpu.mem_read(other + 5, 1)[0]) == reuse
        set_action(1, 0)
        press(0)
    g.cpu.hook_del(g.traps.pop(0x2B99D4))
    print("XR interruption closes both strikes and preserves a reassigned contact")

    start(4)
    tick(25)
    assert g.half(blade + 52) == 0xFFFF
    tick(26)
    assert expand(blade)[:5] == (1, 125., -48., 100., 120.)
    # The next pose cannot drag an explosion along with the weapon.
    g.cpu.mem_write(markers + 160 + 64, struct.pack("<3f", 600, 80, 420))
    assert expand(blade)[:5] == (1, 125., -48., 100., 120.)
    assert damage(blade, (-48, 100, 251)) == 0
    assert damage(blade, (-48, 100, 249)) == 21
    start(27)
    tick(24)
    assert expand(other)[:5] == (1, 125., 600., 80., 420.)
    start(10)
    tick(18)
    assert expand(other)[:5] == (1, 150., 33., 80., 170.)
    assert damage(other, (33, 80, 326)) == 0
    assert damage(other, (33, 80, 324)) == 14
    # Retire both initial contacts and ensure the second explosion samples
    # its own marker when GU reuses the first slot.
    for _ in range(6):
        for hit in (blade, other):
            g.run(0x16919C, hit)
    tick(38)
    for _ in range(6):
        g.run(0x16919C, blade)
    g.cpu.mem_write(markers + 64, struct.pack("<3f", 42, 55, 67))
    tick(50)
    assert expand(blade)[:5] == (1, 150., 42., 55., 67.)
    assert damage(blade, (42, 55, 67)) == 17

    # Let the dive cycle run without a floor or walls.
    for pc in (0x2A84D8, 0x49C0C, 0x539F4C):
        if pc not in g.traps:
            g.stub(pc, lambda *_: 0)
    start(16)
    tick(14)
    assert expand(blade)[:5] == (1, 150., 42., 55., 67.)
    tick(23, 23)
    assert g.half(actor + 1204) == 1410
    tick(0)
    assert expand(other)[:5] == (1, 150., 50., 80., 20.)
    start(17)
    g.cpu.mem_write(actor + 64, struct.pack("<3f", 10, 20, 30))
    g.put(actor + 4076, 0x4000)
    tick(6)
    kind, radius, x, y, z, *_ = expand(other)
    assert (kind, radius) == (1, 150.) and abs(x - 110) + abs(y - 20) + abs(z - 30) < .01
    g.put(actor + 4076, 0)
    g.cpu.mem_write(markers + 64, struct.pack("<3f", *rising_origin))

    attack(0x100, 4, 1404)
    for _ in range(30):
        g.run(callbacks["IndependentMelee"], actor, 21, 0x3F800000, 0)
    attack(0x4000, 18, 1422)
    press(0)
    handoff(1, 1402, 35, 36, 24, 350)
    handoff(28, 1402, 35, 36, 24, 350)
    handoff(5, 1405, 16, 28, 27, 350)
    g.put(actor + 9120, 0)
    start(4)
    tick(26)
    assert expand(blade)[:5] == (1, 125., -300., 90., 125.)
    print("XR grip changes, stable strike IDs, blast anchors, sphere boundaries and GU damage passed")
