================================================================================
   MHGU-Recomp MHF-Z Legend Rasta Mod v2.5 (English) - README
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
  - 1: / 2: / 3:           : Press [A] to open the scrollable roster picker
                             (including "Custom Rasta"); or press [Left / Right]
                             to quick-cycle a slot. Built-in Rastas wear their
                             signature armor with progression-scaled stats.
  - Style Settings >       : Press [A] to open the per-slot Style submenu:
                             * All 6 native MHGU styles: Guild (2 Arts),
                               Striker (3 Arts), Aerial (1 Art), Adept (1 Art),
                               Valor (1 Art), Alchemy (3 SP Arts)
                             * Frontier Extreme Style (SDK): GS/DB/LS/SA/SnS/GL
                               (requires `1-frontier-weapons`)
                             * Hagyoku Style (SDK): Lance/HBG/CB/Bow
                               (requires `霸玉风格` Hagyoku plugins)
                             * Every style drives unique combat AI (Aerial vaults,
                               Adept evades/guards & counters, Valor Sheathe
                               cancels, Striker aggression, Extreme & Hagyoku
                               combos) and casts ready Lv3 Hunter Arts automatically!
  - Custom Rasta: Face >   : Press [A] to sculpt your Custom Rasta directly in
                             MHGU's native Item Box with LIVE 3D preview (zero
                             Forge ImGui required!):
                             * Name: Press [A] to open MHGU's real native system
                               keyboard and type ANY arbitrary UTF-8 name (or
                               press [Left / Right] to cycle quick presets);
                             * Gender, Face (1-18), Hair (1-30), Features (1-18),
                               Innerwear (1-8), Voice (1-20), Eye Color (1-16),
                               plus Skin / Hair / Makeup / Clothing presets AND
                               full 0-255 R/G/B fine tuning!
  - Custom Rasta: Equip >  : Press [A] to open MHGU's real native "Manage
                             Equipment" (`Change Equipment`) screen directly for
                             your Custom Rasta! Pick any weapon, 5 armor pieces,
                             talisman, decorations, transmog, pigments, or SDK
                             extended weapon with live 3D Custom Rasta preview —
                             identical to normal equipping. Closing the screen
                             auto-saves to your Custom Rasta and restores your
                             own hunter's gear untouched!
  - Power: Follower /      : Press [A] or [Left / Right] to switch balance tier
    Standard / Classic       (NEW in v2.1, auto-saved):
                             * Follower (Default): Sunbreak Follower-inspired
                               balance — universal AI damage & part-flinch
                               scaling (45% for 1 Rasta, 35% each for 2, 25%
                               each for 3 across ALL native + SDK extended
                               weapons & Custom Rasta; player damage untouched),
                               100% damage taken, 25s down recovery, max 3
                               Lifepowders/Dusts per Rasta per quest.
                             * Standard: 55% AI damage, 85% taken, 20s recovery,
                               max 5 powders per Rasta per quest.
                             * Classic: 100% uncapped AI damage, 75% taken, 15s
                               recovery, unlimited powders.
  - Aggro: Draw Aggro /    : Press [A] or [Left / Right] to toggle:
    Aggro: No Aggro          * Draw Aggro (Default): Monsters target both you
                               and AI Rastas naturally like multiplayer.
                             * No Aggro: Monsters completely ignore AI Rastas
                               for targeting/aggro and stay focused on you
                               (great for head-sniping / Guard Point / Valor
                               counters while Rastas still deal damage & heal).
  - Bench All Rastas       : Press [A] to set all 3 slots to Off immediately.
  - Back to Box            : Press [A] or [B] to return to the Item Box menu.

[Forge ImGui Visual Studio (Updated in v2.5)]
  - Open the MHGU-Recomp / Forge plugin menu and expand "Legend Rasta v2.5" for
    full visual editing anywhere (Village, House, Hub, Prep Area, or Quest):
    1) Power Tier, Squad, Styles & Hunter Arts: Pick a balance tier (Follower /
       Standard / Classic), choose companions, switch styles (Native 6 +
       Extreme + Hagyoku), and override individual Hunter Arts I/II/III & SP.
    2) Custom Rasta Studio: Edit a live UTF-8 hunter name (shown directly in the
       roster & HUD), unrestricted face sculpting (Gender / Face / Hair / Makeup
       / Innerwear / Voice / Eye Color), full 24-bit RGB color pickers (Skin /
       Hair / Makeup / Clothing + 5-piece Armor Pigments), and a Live 3D Preview
       toggle in Village/House/Hub (auto-restores your hunter on quest start).
    * Auto-saved to savedata (`legend_rasta_squad.ini` + `legend_rasta_custom.bin`)
      and synced both ways with the Item Box menu!

  * Capture Quest Protection: On active Capture Quests, Rastas automatically
    sheathe and hold fire once the target drops to <= 26% HP.
  * Solo Gathering Hub Compatibility: All companions spawn via `0-mhgu-sdk`
    `HunterPartyV1` (`Role::Simulated`), keeping host Magnet Spike Magnetic Bind
    (`GroundHoldV1`) fully functional in solo Hub hunts.

[Level 2: Scrollable Roster Picker (press A on any slot)]
  - Displays 9 visible rows scrolling smoothly across all 20 entries
    (Off + 17 Companion Hunters + Custom INI + Custom Rasta at the end, showing
    your custom name):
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

2) Loose Follow, Zero Same-Area Teleport & Natural Zone-Doorway Arrival (NEW in v2.5):
   - Outside combat, Rastas roam independently around you with natural strolling
     and pauses rather than hugging your heels, and bias away from unengaged
     large monsters.
   - ZERO same-area teleportation: while in the same area, Rastas NEVER warp
     for distance, elevation, zone-edge touches, or terrain snags — they sprint
     on foot with automatic wall-slide obstacle detouring, ledge auto-climbing,
     and inward zone-edge recovery.
   - Natural doorway arrival on area change: when you enter a new zone, your
     Rastas arrive staggered (~1.8s / ~2.5s / ~3.2s) right at the zone entrance
     where you entered and sprint in to join you like real multiplayer teammates.

3) Power Tiers, Universal AI Damage Scaling & Zero-Cart Recovery (NEW in v2.1):
   - Weapon raw scales across 12 progression tiers, AND in the default
     "Follower" tier every AI Rasta hit (melee, gunner, shells, phials, Hunter
     Arts, Tonfa, Magnet Spike, Accel Axe, Custom Rasta) is scaled dynamically
     by party size (45% / 35% / 25% for 1 / 2 / 3 Rastas) for both HP and part
     flinch — keeping you the star of the hunt while still feeling lively.
     Switch to "Standard" or "Classic" anytime in the Item Box or Forge ImGui.
   - Fatal hits trigger MHF-Z's downed recovery (25s Follower / 20s Standard /
     15s Classic invulnerable recovery to full HP) and NEVER consume quest carts.

4) Real Lifepowder & Dust of Life Support (Anti-Simultaneous Lock + Pouch Cap):
   - Flora and Chilka sheathe and use real MHGU Lifepowder (+50 HP at <= 50% HP)
     or Dust of Life (+80 HP at <= 32% HP) with the authentic raise-and-crush
     animation, sparkling dust cloud VFX, SFX, and green heal sparkles on every
     teammate (zero consumption of your own item pouch).
   - 50s personal cooldown, 22s team-wide stagger, AND a strict party-wide
     mutual-exclusion lock so two or three Rastas NEVER throw powders at the
     same time. Default "Follower" tier caps each Rasta at 3 powders per quest
     (matching a real hunter's pouch; interrupted throws don't waste a charge).


6. ADVANCED CONFIGURATION (legend_rasta.ini)
--------------------------------------------------------------------------------
Path: mods/z-legend-rasta/romfs/nativeNX/legend_rasta.ini
Reloaded automatically on every quest start (no game restart needed):
  - power_tier = follower      Balance tier (follower [default] / standard / classic)
  - damage_dealt_pct = auto    Optional override: AI damage dealt % (1-200, auto = tier)
  - damage_taken_pct = auto    Optional override: AI damage taken % (0 = invuln, auto = tier)
  - no_cart = 1                Intercept fatal hits into downed recovery
  - recover_sec = auto         Optional override: downed recovery sec (auto = tier)
  - max_heals_per_quest = auto Optional override: max powders/quest/Rasta (0 = inf, auto = tier)
  - support_heal_pct = 50      HP% threshold for Lifepowder / Dust of Life
  - support_heal_amount = 50   Lifepowder HP restored (Dust of Life = 80)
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
