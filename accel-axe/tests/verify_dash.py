"""Check drawn recoveries, terrain tilt and the airborne handoff from built assets."""

import math
import struct

from unicorn.arm_const import UC_ARM_REG_S0

from verify_packed_release import KINDS


def rotations(lmt, track, frame):
    word, = struct.unpack_from("<Q", lmt, track + frame * 8)
    fields = [(word >> shift) & 0x3fff for shift in (42, 28, 14, 0)]
    quat = [v if v < 8192 else v - 16383 for v in fields]
    length = math.hypot(*quat)
    return tuple(c / length for c in quat)


def rotate(q, v):
    x, y, z, w = q
    a, b, c = v
    dx, dy, dz = 2 * (y*c - z*b), 2 * (z*a - x*c), 2 * (x*b - y*a)
    return a + w*dx + y*dz - z*dy, b + w*dy + z*dx - x*dz, c + w*dz + x*dy - y*dx


def edge_and_wrist(q, pelvis):
    # Representative point on the cutting edge, through the left socket and
    # GU body 001 chain. Coordinates are relative to the moving hunter.
    point = rotate((-0.212631, -0.212631, 0.674380, 0.674380), (0, -100, 128))
    point = tuple(a + b for a, b in zip(point, (3, -2, -4)))
    wrist = (0, 0, 0)
    for rotation, offset in (
        (8, (26, 0, 0)), (7, (27.5, 0, 0)),
        (6, (13.5, 2, 0)), (5, (3, 19.6, -2)), (2, (0, 15.4, 0)),
        (1, (0, 0, 0)), (0, pelvis),
    ):
        point = tuple(a + b for a, b in zip(rotate(q[rotation], point), offset))
        wrist = tuple(a + b for a, b in zip(rotate(q[rotation], wrist), offset))
    return point, wrist


# Contact frames after expansion to 115 samples.
REAR_PLANT = 73
UPRIGHT = 88
FRONT_PLANT = 102


def verify_ground_step(front, rear, toes, turns, edge):
    # World positions include root travel. The front foot supports the rear
    # step, then follows the turn once the rear foot is carrying the load.
    assert max(math.dist(p, front[40]) for p in front[40:77]) < .3
    assert max(math.dist(p, rear[-1]) for p in rear[REAR_PLANT:]) < .3
    assert max(math.dist(p, toes[40]) for p in toes[40:50]) < .3
    assert 7 < max(p[1] for p in toes[49:REAR_PLANT + 1]) < 12
    assert rear[49][2] - rear[REAR_PLANT][2] > 15
    assert 17 < max(p[1] for p in front[REAR_PLANT:FRONT_PLANT]) < 22
    assert front[REAR_PLANT][0] - front[88][0] > 12 and front[-1][0] - front[88][0] > 6
    assert max(math.dist(p, front[-1]) for p in front[FRONT_PLANT:]) < .3
    for foot in (front, rear):
        assert max(math.dist(a, b) for a, b in zip(foot[40:], foot[41:])) < 4

    # The hips turn first. The blade passes the centerline after the waist
    # turns and before the rear foot lands.
    assert edge[42][0] < edge[40][0] < edge[46][0]
    hip = next(f for f in range(40, len(turns)) if turns[f][0] <= 0)
    waist = next(f for f in range(40, len(turns)) if turns[f][1] <= 0)
    assert 55 < hip < waist - 4 and waist < REAR_PLANT, (hip, waist)
    assert edge[hip][0] > 120 and edge[waist][0] > 0 > edge[REAR_PLANT][0]


def verify_recovery(pelvis, chest_yaw, reach, wrists, edge):
    # Standing A loads the opposite side, turns past idle and unwinds as the
    # lead foot returns. A frozen torso with only wrist movement must fail.
    assert pelvis[55][0] > 8 and pelvis[84][0] < -14 and abs(pelvis[FRONT_PLANT][0]) < 2
    heights = [p[1] for p in pelvis]
    assert heights[88] - heights[55] > 27 and 3 < heights[88] - heights[FRONT_PLANT] < 7
    assert max(abs(b - a) for a, b in zip(heights[40:], heights[41:])) < 2
    assert all(b + .05 >= a for a, b in zip(heights[55:88], heights[56:89]))
    assert chest_yaw[REAR_PLANT] > 10 and chest_yaw[92] < -60
    assert 13 < chest_yaw[-1] - chest_yaw[FRONT_PLANT] < 22
    for f in range(94, 112, 3):
        assert chest_yaw[f] < chest_yaw[f + 3]
        assert wrists[f][1] < wrists[f + 3][1]

    # The arm stays open through the passing sweep. Lift through the grip and
    # blade together, then lower the axe continuously while finishing the step.
    assert reach[40] > 45 and 35 < min(reach[40:]) < 41 and reach[-1] > 45
    assert edge[52][2] < 0 and edge[REAR_PLANT][2] > 155 and edge[88][0] < -140
    assert min(y for _, y, _ in edge[40:FRONT_PLANT]) > 10
    peak = max(range(58, len(edge)), key=lambda f: edge[f][1])
    assert 82 <= peak <= 90 and 70 < edge[peak][1] < 90
    assert wrists[peak][1] - wrists[58][1] > 15 and edge[peak][1] - edge[58][1] > 55
    assert all(b[1] <= a[1] + .05 for a, b in zip(edge[peak:], edge[peak + 1:]))
    steps = [math.dist(a, b) for a, b in zip(edge[40:], edge[41:])]
    assert max(steps) < 19 and min(steps[:-5]) > 1 and min(steps[-5:]) > .25, steps
    assert steps[-1] < steps[-5] < steps[-10], steps


def torso_tilt(q):
    # Direction from the pelvis to the base of the head in GU body 001.
    v = rotate(q[3], (0, 12.8, 3.5))
    v = rotate(q[2], (v[0], v[1] + 22.7, v[2] - 5.5))
    x, y, z = rotate(q[0], rotate(q[1], (v[0], v[1] + 15.4, v[2])))
    return math.degrees(math.atan2(x, y)), math.degrees(math.atan2(z, y))


def sole_normal(q, hip):
    axis = (0, 1, 0)
    for bone in (hip + 2, hip + 1, hip, 0):
        axis = rotate(q[bone], axis)
    return axis


def verify_idle_handoff(arc, clip, poses, pelvis):
    # Compare with the actual drawn idle 1001, not the lunge's end pose.
    idle = arc[r"player\mot\xr_ax\0", KINDS[".lmt"]]
    header, = struct.unpack_from("<I", idle, 8 + 4)
    table, count = struct.unpack_from("<2I", idle, header)
    start = {}
    for row in range(table, table + count * 36, 36):
        fmt, usage, _, bone, _, size, data = struct.unpack_from("<4BfII", idle, row)
        if usage == 0:
            assert fmt == 6 and size
            start[bone] = rotations(idle, data, 0)
        if usage == 1 and bone == 0:
            assert math.dist(pelvis, struct.unpack_from("<3f", idle, row + 16)) < .01
    end = poses[-1]
    assert end.keys() == start.keys()
    for bone, q in start.items():
        assert abs(sum(a*b for a, b in zip(q, end[bone]))) > .999999, bone
    # A matching final pose alone can hide an earlier lean past vertical.
    target = torso_tilt(start)
    tilts = [torso_tilt(q) for q in poses]
    errors = [math.dist(t, target) for t in tilts]
    # Native XR recoveries finish leveling five intervals before idle.
    # The custom dash already straightens as the front foot lifts.
    upright = UPRIGHT if clip == 1453 else len(poses) - 6
    start_rise = REAR_PLANT if clip == 1453 else upright - 7
    tolerance = 0 if clip == 1453 else .08  # Quantization when already upright.
    for f in range(start_rise, upright):
        assert errors[f + 1] < errors[f] + tolerance, (clip, f, errors[f:f + 2])
        assert math.dist(tilts[f], tilts[f + 1]) < 3.6, (clip, f)
    assert max(errors[upright:]) < .3, (clip, errors[upright:])
    if clip == 1402:
        # The original sweep tipped forward a second time near frame 136.
        assert max(errors[120:]) < 12, errors[120:]

    # World up in pelvis space ignores the yaw still needed to finish the turn.
    def up(q):
        x, y, z, w = q[0]
        return rotate((-x, -y, -z, w), (0, 1, 0))

    assert max(math.dist(up(q), up(start)) for q in poses[upright:]) < .005, clip
    contacts = ((17, REAR_PLANT), (14, FRONT_PLANT - 8)) if clip == 1453 else ((17, -3), (14, -3))
    for hip, frame in contacts:
        normal = sole_normal(start, hip)
        assert max(math.dist(sole_normal(q, hip), normal) for q in poses[frame:]) < .015, (clip, hip)


# Built lengths, including the landing, brake and legacy rising slash.
DRAWN_FRAMES = {
    1023: 47, 1027: 61, 1401: 107, 1402: 153, 1403: 185, 1404: 191, 1405: 177,
    1406: 115, 1411: 145, 1414: 183, 1420: 277, 1421: 127, 1422: 107,
    1439: 177, 1452: 307, 1453: 115, 1455: 185,
}


def verify_grip_handoff(g, actor, socket, clip, poses, pelvis):
    # Query the actual NRO socket, including the subframe chosen by Full Accel.
    catch = 98 if clip == 1402 else 17
    result = g.alloc(40)
    sex = g.get(actor + 5060) + 1240
    old_sex = bytes(g.cpu.mem_read(sex, 1))
    old_frame, old_blend = g.get(actor + 1280), g.get(actor + 1268)
    g.put(actor + 1268, 0)

    def sample(frame, female):
        g.cpu.mem_write(actor + 1280, struct.pack("<f", frame))
        g.run(socket, result, actor, 0x10000 | clip, 1, 0, 0)
        joint, *transform = struct.unpack("<I7f", g.cpu.mem_read(result, 32))
        assert joint == (12 if frame < catch else 8), (frame, joint)
        sign = 1 if joint == 8 else -1
        width = 3 if female else 4
        f = int(frame)
        t = frame - f

        def blend(a, b):
            return tuple(x + t * (y - x) for x, y in zip(a, b))

        edge = rotate(transform[3:], (0, -100, 128))
        grip = transform[:3]
        edge = tuple(a + b for a, b in zip(grip, edge))
        for j, offset in (
            (joint, (26 * sign, 0, 0)), (joint - 1, (27.5 * sign, 0, 0)),
            (joint - 2, ((width + 10.5) * sign, 2, 0)), (joint - 3, (width * sign, 19.6, -2)),
            (2, (0, 15.4, 0)), (1, (0, 0, 0)), (0, blend(pelvis[f], pelvis[f + 1])),
        ):
            q = blend(poses[f][j], poses[f + 1][j])
            q = tuple(x / math.hypot(*q) for x in q)
            grip = tuple(a + b for a, b in zip(rotate(q, grip), offset))
            edge = tuple(a + b for a, b in zip(rotate(q, edge), offset))
        return grip, edge

    for female in (0, 1):
        g.cpu.mem_write(sex, bytes([female]))
        before, after = sample(catch - .001, female), sample(catch, female)
        assert math.dist(before[0], after[0]) < .1 and math.dist(before[1], after[1]) < .3
        for step in (1., 1.1, 2., 2.2):
            path = [sample(catch - 4 + i * step, female) for i in range(int(10 / step) + 1)]
            for (a, u), (b, v) in zip(path, path[1:]):
                if clip != 1402:
                    assert math.dist(a, b) < 12 * step
                    assert 7 * step < math.dist(u, v) < 27 * step, (clip, female, u, v)
                    assert v[2] < u[2], (clip, female, u, v)
                    continue
                assert math.dist(a, b) < 6 * step
                assert 4 * step < math.dist(u, v) < 11 * step, (female, step, u, v)
                assert v[0] < u[0] and v[2] < u[2], (female, step, u, v)
    g.cpu.mem_write(sex, old_sex)
    g.put(actor + 1280, old_frame)
    g.put(actor + 1268, old_blend)
    print(f"XR {clip} transfer and blade path passed on both rigs at 30/60 Hz and both speeds")


def verify_gaits(arc):
    lmt = arc[r"player\mot\xr_ax\0", KINDS[".lmt"]]
    slot = 26
    header, = struct.unpack_from("<I", lmt, 8 + 4 * slot)
    table, count, frames, restart = struct.unpack_from("<4I", lmt, header)
    assert (frames, restart) == (139, 115)
    tracks = {}
    for row in range(table, table + 36 * count, 36):
        fmt, usage, _, bone, _, size, data = struct.unpack_from("<4BfII", lmt, row)
        assert size == 8 * frames and fmt == (6 if usage == 0 else 4)
        tracks[usage, bone] = data, struct.unpack_from("<I", lmt, row + 32)[0]

    def position(usage, bone, frame):
        data, ext = tracks[usage, bone]
        values = struct.unpack_from("<3H", lmt, data + frame * 8)
        scale = struct.unpack_from("<3f", lmt, ext)
        base = struct.unpack_from("<3f", lmt, ext + 16)
        return tuple(b + s * v / 65535 for b, s, v in zip(base, scale, values))

    pelvis, lean, wrist, feet = [], [], [], {14: [], 17: []}
    travel = 0.
    metrics = []
    for f in range(frames):
        q = {j: rotations(lmt, addr, f) for (u, j), (addr, _) in tracks.items() if u == 0}
        root = position(4, 255, f)
        assert abs(root[2] - travel) < .05
        t = min(1., max(0., (f + .5 - 20.) / 72.))
        coast = min(1., max(0., (f + .5 - 70.) / 38.))
        travel += 528.0172 * (1.1 - .3*t*t*(3-2*t) - .2*coast*coast*(3-2*coast)) / 23
        hip = position(1, 0, f)
        pelvis.append(hip[1])
        lean.append(torso_tilt(q)[1])
        edge, hand = edge_and_wrist(q, hip)
        assert edge[1] > 15, (slot, f, edge)
        wrist.append(hand[2])
        for leg, side in ((14, 10), (17, -10)):
            x, y, z = rotate(q[leg+1], (0, -36, 0))
            x, y, z = rotate(q[leg], (x, y-40, z))
            delta = rotate(q[0], (x + side, y-18.6, z))
            feet[leg].append(tuple(a+b+c for a, b, c in zip(root, hip, delta)))
        if f == restart:
            first, first_hip = q, hip
        if f % 23 == 22:
            metrics.append((sum(pelvis[-23:])/23, sum(lean[-23:])/23,
                            max(wrist[-23:])-min(wrist[-23:]), max(p[1] for p in feet[17][-23:])))
    assert math.dist(first_hip, hip) < .01
    for j in q:
        assert abs(sum(a*b for a, b in zip(q[j], first[j]))) > .99999
    for leg, center in ((14, 10), (17, 20)):
        pts = feet[leg]
        for c in range(center, frames, 23):
            assert 9 < min(p[1] for p in pts[c-2:c+3]) < 11
            assert max(math.dist(pts[c], pts[f]) for f in (c-1, c+1)) < 1.4
    high, normal, low = metrics[0], metrics[2], metrics[-1]
    assert high[0] < normal[0] < low[0]
    assert all(high[i] > normal[i] > low[i] for i in (1, 2, 3)), metrics
    print("XR gait loops: stride, foot contacts, lean, arm swing and blade clearance passed")


def verify_recovery_poses(arc, g, actor, socket):
    verify_gaits(arc)
    endpoints = {}
    for clip, expected in {**DRAWN_FRAMES, 1451: 77, 1454: 45}.items():
        bank, slot = divmod(clip - 1000, 100)
        lmt = arc[rf"player\mot\xr_ax\{bank}", KINDS[".lmt"]]
        header, = struct.unpack_from("<I", lmt, 8 + slot * 4)
        table, count, frames = struct.unpack_from("<3I", lmt, header)
        assert frames == expected
        tracks = {}
        for row in range(table, table + count * 36, 36):
            fmt, usage, _, bone, _, size, data = struct.unpack_from("<4BfII", lmt, row)
            assert size == frames * 8 and fmt == (6 if usage == 0 else 4)
            tracks[usage, bone] = data, struct.unpack_from("<I", lmt, row + 32)[0]

        def position(usage, bone, frame, axis):
            data, ext = tracks[usage, bone]
            raw, = struct.unpack_from("<H", lmt, data + frame * 8 + axis * 2)
            scale, offset = struct.unpack_from("<f12xf", lmt, ext + axis * 4)
            return offset + scale * raw / 65535

        heights = []
        edge, wrists = [], []
        front, rear, toes, turns = [], [], [], []
        chest_yaw = []
        reach = []
        poses, pelvis = [], []
        for f in range(frames):
            q = {bone: rotations(lmt, addr, f) for (usage, bone), (addr, _) in tracks.items() if usage == 0}
            # GU male and female body 001 share these hip, knee and ankle offsets.
            origin = tuple(position(1, 0, f, k) + position(4, 255, f, k) for k in range(3))

            def foot(hip, side, offset=(0, 0, 0)):
                tip = rotate(q[hip + 2], offset)
                shin = rotate(q[hip + 1], (tip[0], tip[1] - 36, tip[2]))
                leg = rotate(q[hip], (shin[0], shin[1] - 40, shin[2]))
                delta = rotate(q[0], (leg[0] + side, leg[1] - 18.6, leg[2]))
                return tuple(a + b for a, b in zip(origin, delta))

            front.append(foot(14, 10))
            rear.append(foot(17, -10))
            heights.append(min(front[-1][1], rear[-1][1]))
            poses.append(q)
            pelvis.append(tuple(position(1, 0, f, axis) for axis in range(3)))
            if clip == 1453:
                toes.append(foot(17, -10, (0, -8, 15)))
                forward = (0, 0, 1)
                turns.append((rotate(q[0], forward)[0], rotate(q[0], rotate(q[1], forward))[0]))
                x, _, z = rotate(q[0], rotate(q[1], rotate(q[2], forward)))
                chest_yaw.append(math.degrees(math.atan2(x, z)))
                # Shoulder-to-grip distance in upper-arm space, GU body 001.
                forearm = rotate(q[7], (26, 0, 0))
                reach.append(math.dist((-27.5, 0, 0), forearm))
                tip, grip = edge_and_wrist(q, pelvis[-1])
                edge.append(tip)
                wrists.append(grip)
        if clip == 1421:
            # Back-avoid steering assumes the actual clip retreats along -Z.
            dx, dz = (position(4, 255, frames - 1, axis) - position(4, 255, 0, axis)
                      for axis in (0, 2))
            assert abs(dx) < .01 and dz < -1000, (dx, dz)
        if clip in (1404, 1402):
            frame = 80 if clip == 1404 else 24
            endpoints[clip] = poses[frame], pelvis[frame]
        if clip == 1454:
            for key, frame in ((1404, 0), (1402, -1)):
                target, origin = endpoints[key]
                assert math.dist(pelvis[frame], origin) < .01
                for j, q in target.items():
                    assert abs(sum(x*y for x, y in zip(q, poses[frame][j]))) > .999999
            for a, b in zip(poses, poses[1:]):
                assert all(abs(sum(x*y for x, y in zip(a[j], b[j]))) > .996 for j in a)
            assert 9 < min(heights) <= max(heights) < 11
            assert max(math.dist(pt, rear[0]) for pt in rear[:17]) < .1
            assert max(math.dist(pt, front[-1]) for pt in front[16:]) < .1
            assert front[8][1] > 17 and rear[30][1] > 25
            assert edge_and_wrist(poses[20], pelvis[20])[0][1] > 45
            print("XR 1454 turn: both handoffs, planted feet and blade lift passed")
            continue
        if clip == 1451:
            assert min(heights) > 45, "air spin was grounded"
            continue
        if clip in (1402, 1403, 1455):
            verify_grip_handoff(g, actor, socket, clip, poses, pelvis)
        verify_idle_handoff(arc, clip, poses, pelvis[-1])
        assert min(heights[-20:]) > 8 and max(heights[-20:]) < 13, (clip, heights[-20:])
        for foot in (front, rear):
            assert max(math.dist(a, b) for a, b in zip(foot[-3:], foot[-2:])) < .7, clip
        if clip not in (1406, 1453):
            continue
        assert min(heights) > 8 and max(heights) < 65, (clip, min(heights), max(heights))
        assert max(heights[:5] + heights[38:]) < 13, (slot, heights)
        if clip == 1453:
            # Preserve the elevated spin. After landing the pelvis must settle
            # without a second hop, even if one ankle remains planted throughout.
            assert edge[18][0] > 90 and edge[18][1] > 180 and edge[28][0] < -90
            verify_ground_step(front, rear, toes, turns, edge)
            assert min(heights[40:]) > 9 and max(heights[40:]) < 11
            verify_recovery(pelvis, chest_yaw, reach, wrists, edge)
            assert abs(position(4, 255, frames - 1, 2) - 310) < .01
            assert struct.unpack_from("<f", lmt, header + 24) == (310.,)
    print(f"XR {len(DRAWN_FRAMES)} drawn recoveries match idle with stable hip, torso and sole angles")
    print("XR dash spin, standing A weight transfer, foot contacts, grip lift and counterturn, travel and idle handoff passed")


def verify_recovery_tilt(elf):
    # GU applies terrain pitch and roll to the entire skeleton, including the
    # feet. Verify the native angle update separately from the LMT tracks.
    from verify_slope import IDLE, SLOPE, TILT, custom, scene

    g, actor, change, update = scene(elf, "accel-axe", 8, 0x174D838)
    inputs, clock = g.alloc(40), g.alloc(128)
    g.put(0x2126764, clock)

    def inclination():
        g.run(TILT, actor)
        return math.hypot(*(struct.unpack("<h", g.cpu.mem_read(actor + k, 2))[0]
                            for k in (4072, 4080))) * 360 / 65536

    def replay(state, clip, degrees, yaw, step):
        last = DRAWN_FRAMES[clip] - 1
        release = 40 if clip == 1453 else max(48, last - 60)
        for addr in (actor + 28, clock + 104):
            g.cpu.mem_write(addr, struct.pack("<f", step))
        g.put(actor + 4076, yaw)
        g.put(actor + 5280, yaw)
        angle = math.radians(degrees)
        g.cpu.mem_write(actor + 4224, struct.pack("<3f", 0, math.cos(angle), math.sin(angle)))
        change(*custom(state))
        g.put(actor + 1204, 0)
        for frame in range(0, last + 1, step):
            g.cpu.mem_write(actor + 1276, struct.pack("<3f", frame + step, frame, last))
            g.cpu.mem_write(actor + 1206, bytes([4 if frame == last else 0]))
            g.run(update, actor, inputs)
            if frame < last:
                assert g.half(actor + 1204) == clip, (clip, frame)
                flags = g.get(actor + 9488)
                assert flags & 2 and bool(flags & SLOPE) == (frame < release), (clip, frame, flags)
            tilt = inclination()
            if not degrees:
                assert tilt == 0, frame
            elif frame == 38:
                assert tilt > degrees * .85, tilt
            elif frame >= release:
                assert previous * .8 - .05 <= tilt <= previous, (frame, previous, tilt)
            previous = tilt
        assert (g.half(actor + 9478), g.half(actor + 9482)) == IDLE
        g.run(0x2CD7A4, actor)
        limit = .2 if clip == 1453 else .6
        assert tilt < limit and abs(inclination() - tilt) < .1, (clip, tilt)

    for degrees, yaw, step in ((0, 0, 1), (3, 0x4000, 2), (24, 0, 1), (24, 0x4000, 2)):
        replay(27, 1453, degrees, yaw, step)
    for state, clip in ((0, 1401), (1, 1402), (2, 1403), (29, 1455), (4, 1404), (5, 1405), (9, 1406),
                        (10, 1414), (12, 1420), (13, 1421), (17, 1411), (18, 1422), (19, 1452)):
        replay(state, clip, 24, 0x4000, 2)
    print("XR attacks keep slope alignment through the swing and level before idle")


def verify_air_landing(g, actor, callbacks, set_action, dispatch):
    # Run after the contact replay. Supply a floor only after the swing ends.
    landed = False
    probes = []

    def integrate(*_):
        if g.get(actor + 4132):
            g.cpu.mem_write(actor + 4116, struct.pack("<f", -5.))

    def floor(*_):
        probes.append(g.cpu.reg_read(UC_ARM_REG_S0))
        return int(landed)

    for pc, fn in ((0x539F4C, integrate), (0x2A84D8, floor)):
        g.cpu.hook_del(g.traps.pop(pc))
        g.stub(pc, fn)

    def tick(frame, end):
        g.cpu.mem_write(actor + 1280, struct.pack("<ff", frame, end))
        g.run(dispatch, actor)
        return g.half(actor + 1204)

    for hit in (12320, 12504):
        g.run(0x1687A8, actor + hit)
    set_action(16, 0x8000 + 26)
    g.put(actor + 10057, 1)
    g.run(dispatch, actor)
    assert tick(65, 77) == 1451 and not probes
    assert tick(68, 77) == 1451 and probes == [0]
    assert tick(77, 77) == 1022
    assert tick(64, 83) == 1022 and g.get(actor + 10057) & 0x40
    position = g.get(callbacks["StylePositionState"])
    assert not g.run(position, actor) & 2
    landed = True
    assert tick(66, 83) == 1023 and not g.get(actor + 10057) & 0x40
    assert g.run(position, actor) & 2
    assert tick(10, 47) == 1023 and not any(probes)
    print("XR air dash completes, descends and enters 1023 only on ground contact")
