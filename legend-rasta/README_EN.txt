================================================================================
   MHGU-Recomp MHF-Z Legend Rasta Mod v1.4 (English) - README
   Author: zeph
================================================================================

1. OVERVIEW
--------------------------------------------------------------------------------
This mod brings the "Legend Rasta" AI companion hunter system from Monster
Hunter Frontier Z (MHF-Z) into MHGU-Recomp (PC Recompilation). It now covers
ALL weapon classes with 17 built-in companion hunters (all 14 official MHF-Z
Legend Rastas + Taunie Li Accel Axe + Master Utsushi Charge Blade + Nero
Insect Glaive):
  - Authentic ported MHF-Z armor sets, HD PC faces/hairstyles, and signature
    weapon models (plus Frontier Tonfa & Magnet Spike visuals), with Capcom
    CTC v22 chest spring physics enabled on all 9 female Legend Rastas
  - Real hunter entities with left-side party HP bars, overhead names,
    weapon-specific combat AI, and Lifepowder party healing
  - Disabled by default (all 3 slots set to Off) so it never interferes with
    normal solo progression — enable or swap companions anytime from your
    Item Box
  - Active in solo quests only; automatically disabled in multiplayer lobbies


2. PREREQUISITE & INSTALLATION
--------------------------------------------------------------------------------
1) Prerequisite Mod:
   - Requires the latest `0-mhgu-sdk` (packaged separately in `0-mhgu-sdk-prerequisite.zip`).
   - Extract `0-mhgu-sdk` into your MHGU-Recomp `mods` folder first:
       <MHGU-Recomp>/mods/0-mhgu-sdk/romfs/nativeNX/plugins/mhgu-sdk.nro
   - For Leila (Tonfa) and Graham (Magnet Spike) to use the real Frontier movesets,
     rigged models, and authentic sheathed poses, update `1-frontier-weapons` to the
     latest `HunterPartyV1`-enabled build (older builds fall back to Aerial DB / Hammer).

2) Install Legend Rasta Mod:
   - Extract the `z-legend-rasta` folder from this archive into your `mods`
     folder:
       <MHGU-Recomp>/mods/z-legend-rasta/
   - Verify the folder structure:
       mods/z-legend-rasta/romfs/nativeNX/plugins/legend_rasta.nro
       mods/z-legend-rasta/romfs/nativeNX/legend_rasta.ini
       mods/z-legend-rasta/romfs/nativeNX/arc/rasta/...
       mods/z-legend-rasta/romfs/nativeNX/table/equipment/...
   - Keep the `z-` folder name prefix so it loads AFTER `0-mhgu-sdk`.

3) Uninstall:
   - Simply delete `mods/z-legend-rasta`. Your save file is untouched.


3. IN-GAME MENU & CONTROLS (RECOMMENDED)
--------------------------------------------------------------------------------
* NOTE: All 3 slots default to "Off". You must assign at least one Rasta in
  the Item Box before they will join your solo hunts.

1) Open the Item Box in your House or the Hub Prep Area.
2) Select "Legend Rasta" in the Item Box menu and press [A] to enter the
   native 2-level squad menu (every change saves automatically to savedata):

[Level 1: Squad Overview]
  - 1: / 2: / 3:           : Press [A] to open the scrollable roster picker;
                             or press [Left / Right] to quick-cycle a slot.
                             All Legend Rastas wear their signature default
                             armor sets with progression-scaled attack/defense.
  - Aggro: Draw Aggro /    : Press [A] or [Left / Right] to toggle:
    Aggro: No Aggro          * Draw Aggro (Default): Monsters target both you
                               and AI Rastas naturally like multiplayer.
                             * No Aggro: Monsters completely ignore AI Rastas
                               for targeting/aggro and stay focused on you
                               (great for head-sniping / Guard Point / Valor
                               counters while Rastas still deal damage & heal).
  - Bench All Rastas       : Press [A] to set all 3 slots to Off immediately.
  - Back to Box            : Press [A] or [B] to return to the Item Box menu.

  * Capture Quest Protection: On active Capture Quests, Rastas automatically
    sheathe and hold fire once the target drops to <= 26% HP.
  * Solo Gathering Hub Compatibility: All 17 Rastas spawn via `0-mhgu-sdk`
    `HunterPartyV1` (`Role::Simulated`), keeping host Magnet Spike Magnetic Bind
    (`GroundHoldV1`) fully functional in solo Hub hunts.

[Level 2: Scrollable Roster Picker (press A on any slot)]
  - Displays 9 visible rows scrolling smoothly across all 19 entries
    (Off + 17 Companion Hunters + Custom INI):
      * `* ` marks the currently equipped choice for this slot
      * `[P]` marks a Rasta already assigned to another slot (duplicates blocked)
  - [Up / Down]    : Scroll row by row (wraps around)
  - [Left / Right] : Fast page flip (Page 1 <-> Page 2)
  - [A]            : Confirm & auto-save immediately, returning to Overview
  - [B]            : Cancel back to Overview


4. ALL 17 BUILT-IN COMPANION HUNTERS (ALL WEAPON CLASSES)
--------------------------------------------------------------------------------
  INI Key  | Name      | Weapon       | Combat Role & AI Behavior
  ---------+-----------+--------------+---------------------------------------
  flora    | Flora     | SnS          | Agile combos + Lifepowder party healing
  edward   | Edward    | Long Sword   | Gauge building + Spirit Combo vanguard
  frau     | Frau      | Dual Blades  | Demon Mode flurry / Demon Dance / dashes
  reira    | Reira     | Great Sword  | Draw charge slash -> roll & sheathe hit-run
  gineru   | Gineru    | Lance        | Triple poke -> hop reset + shield guard
  chilka   | Chilka    | Hunting Horn | Note combos + recitals + Lifepowder heal
  taizo    | Taizo     | Hammer       | Charged slams & head-sniping KO striker
  keith    | Keith     | Gunlance     | Poke -> shell -> slam Full Burst + guard
  chloe    | Chloe     | Switch Axe   | Axe opener -> Sword morph combos & burst
  tiala    | Tiala     | Light Bowgun | Mid-range mobile rapid fire + evades
  yuwel    | Yuwel     | Heavy Bowgun | Mid-to-long range heavy suppressive fire
  natasha  | Natasha   | Bow          | Critical-distance charges + Power Shots
  leila    | Leila     | Tonfa *      | Authentic Tonfas via HunterPartyV1 (auto-fallback: Aerial DB)
  graham   | Graham    | Magnet *     | Authentic Magnet Spike via HunterPartyV1 (auto-fallback: Hammer)
  taunie   | Taunie Li | Accel Axe *  | Shadow Ops armor + Expedition Special Accel Axe via HunterPartyV1 (fallback: SA)
  utsushi  | Utsushi   | Charge Blade | MHRise Follower armor + Zinogre CB (Charged Slash -> Phials -> Red Shield & AED)
  nero     | Nero      | Insect Glaive| DMC4SE Standard Nero (w/ Devil Bringer) + Hellblade IG & fast Cutting Kinsect

  * Notes:
    With updated `0-mhgu-sdk` (`HunterPartyV1`) + `1-frontier-weapons` /
    upgraded `4-xr-weapons` (Accel Axe v1.1), Leila, Graham, and Taunie Li
    keep their signature weapon models while running full Tonfa, Magnet
    Spike, and Accel Axe movesets alongside the local player. Missing weapon
    plugins fall back cleanly to native weapon carriers.


5. COMBAT & FOLLOWING MECHANICS
--------------------------------------------------------------------------------
1) Player-First Engagement (No Early Aggro / Sleep-Bomb Safe):
   - Rastas will NOT aggro large monsters on sight or wake sleeping monsters.
   - They wait until you hit the monster (melee, ranged, bombs, etc.), attack
     near the monster, or take damage in the same area.
   - Engagement automatically resets when the monster changes zones (e.g.
     limping back to sleep), keeping sleep-bombing completely safe.

2) Loose Follow & Natural Roaming:
   - Outside combat, Rastas roam independently around you with natural
     strolling and pauses rather than hugging your heels, and bias away from
     unengaged large monsters.
   - They sprint to catch up if you run far ahead and follow you across area
     transitions after a ~2.5s delay.

3) Scaling & Zero-Cart Recovery:
   - Weapon attack dynamically scales to ~92% of your equipped weapon's true
     raw across 12 progression tiers.
   - Rastas take 75% damage by default; fatal hits trigger MHF-Z's downed
     recovery (~15s invulnerable recovery to full HP) and NEVER consume quest
     carts.

4) Lifepowder Support:
   - Flora and Chilka trigger party-wide Lifepowder heals (+35 HP) when any
     hunter drops below 60% HP (28s personal cooldown, 12s team-wide stagger).


6. ADVANCED CONFIGURATION (legend_rasta.ini)
--------------------------------------------------------------------------------
Path: mods/z-legend-rasta/romfs/nativeNX/legend_rasta.ini
Reloaded automatically on every quest start (no game restart needed):
  - damage_taken_pct = 75      Damage multiplier taken by Rastas (0 = invuln)
  - no_cart = 1                Intercept fatal hits into downed recovery
  - recover_sec = 15.0         Downed recovery duration in seconds
  - support_heal_pct = 60      HP% threshold for Lifepowder healing
  - support_heal_amount = 35   HP restored per Lifepowder
  - auto_sharpness = 1         Auto-maintain melee sharpness

To replace any slot with a custom MHGU hunter, set that slot to "Custom (INI)"
in the Item Box and edit `[slot1]`~`[slot3]` in `legend_rasta.ini`.


7. EQUIPMENT ID RANGES (MOD COMPATIBILITY)
--------------------------------------------------------------------------------
IDs are placed in a clean range to avoid conflicts with popular mod packs:
  - Armor ID / Armor model_id  : 30001 - 30017
  - Weapon model_id            : 30001 - 30014, 30016 (Utsushi CB), 30017 (Nero IG)
  - Extended weapon IDs        : 30013 (Tonfa), 30014 (Magnet Spike), 30015 (Accel Axe)
  - Native weapon table ID     : 252 (all 14 native classes incl. w13/w14), 253 (w02 Graham / w11 Leila)


8. FEEDBACK & BUG REPORTS
--------------------------------------------------------------------------------
If you encounter any issues or have suggestions, please report:
  1) Any missing weapon/armor/face models or UI text glitches on EN MHGU;
  2) Engagement timing, sleep-bombing safety, aggro toggle, and roaming feel;
  3) Combat behavior across all 17 companion hunters (incl. CB, IG, Accel Axe);
  4) Any conflicts or crashes with other mods (please attach `log.txt`).

Happy hunting!
Original Author: zeph (Please keep credit; do not re-upload without permission.)
================================================================================
