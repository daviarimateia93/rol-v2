# rol-v2: game design

This document describes **the game**, not the technology (that lives in `docs/PLAN.md`). The owner fills it in
over time; each section marks what is **decided** and what is **open**. An agent does not invent design: when a
milestone needs a number or rule that is not here, it asks and records the answer.

Mechanics reference: ROSE Online, as documented in roseonline-like (`docs/reference/combat-units.md`,
`docs/plans/skill-system.md`, `docs/plans/job-system.md`, `docs/ROADMAP.md`). We use the ideas; numbers, names,
world and art are our own.

## 1. Fantasy and audience

- **Decided:** an MMORPG with ROSE's gameplay in a large, continuous open world like Breath of the Wild's;
  stylized, colorful visuals.
- **Open:** the fantasy in one sentence (who the player is and why they explore this world); audience (casual,
  ROSE nostalgics, hardcore?); typical group size (solo, duo, party of 5?).

## 2. Design pillars

- **Decided:** exploring a large, beautiful world; ROSE-style combat and progression; playing together (party,
  guild, player economy).
- **Open:** what the game is **not** (no PvP? no housing? no crafting?). Saying no is what keeps the scope
  possible for one person.

## 3. World

- **Decided:** continuous regions of ~8 × 8 km; dungeons, interiors and closed cities are standalone maps with a
  loading screen; from BotW come the world and the visuals (no climbing, gliding or elaborate physics).
- **Decided for now (milestone 6, D1 and D8):** the ground is walkable up to a slope of **45°** (rise over run 1),
  judged on the drawn triangle the character stands on. A character walking towards steeper ground **stops** at
  most one step before it, going up or down: a cliff is a wall both ways. One already on steep ground (a spawn, a
  teleport, a knockback) may move only where it does not climb, so it can always get off but never further up.
  Monsters (milestone 15) follow the same rule. To be lowered (40° or 35°) if the real terrain makes "rock means you
  cannot climb" read better.
- **Open:** how many regions at launch and the theme of each; biomes (forest, desert, snow...); cities and points
  of interest; the world's story; do the day and night cycle and the weather affect gameplay?

## 4. Character and progression

- **ROSE reference:** attributes (Strength, Dexterity, Intelligence, Concentration, Charm, Sense), a high level
  cap, the starting "Visitor" class and a first class chosen at level 10 (Soldier, Muse, Hawker, Dealer), a
  second class later.
- **Decided for now (milestone 6, D3 and D9; provisional, revisited with the real character in milestone 16):**
  - movement: click on the ground to walk there in a straight line; one speed, **5 m/s measured horizontally**
    (the same uphill and downhill), the default of a player, since every character carries its own speed
    (monsters, speed attributes later);
  - the provisional character is a capsule **1.8 m tall with a 0.35 m radius** (a person); the camera aims at its
    head, 1.6 m up;
  - the chase camera: drag to turn it, the wheel zooms from **2 m to 30 m** (starting at 12 m), looking down at
    **30°** to start, pitch from about **-20° to 83°**; when a hill gets in the way it moves closer at once, and
    goes back out at **10 m/s**.
- **Decided for the milestone 19 encounter:** the local fixture stores the six primary attributes.
  Strength (12 Strength, 9 Dexterity and 9 Concentration) is the default. Mobility (8 Strength,
  11 Dexterity and 11 Concentration) can be assigned by name for local testing. Both use 10
  Intelligence, Charm and Sense. Horizontal move speed is `5 + 0.2 × (Dexterity − 10)` m/s
  within this fixture, yielding 4.8 and 5.2 m/s. A step respects the slope limit along its segment.
- **Decided for the milestone 21 encounter:** both origins start at level 1 as a Visitor with zero
  XP and points. The next four levels cost 30, 45, 60 and 90 XP. Excess carries across levels until
  the level 5 cap. Levels award two attribute points and one skill point. One point raises Strength,
  Dexterity, Concentration or Sense by one. The player can choose Soldier, Muse, Hawker or Dealer
  at level 2 and promote along that line at level 4. Retaliating and aggressive monsters reward
  15 and 30 XP respectively, divided by applied damage among living, present players. Each share
  rounds down. Death preserves progress. See [milestone 21](milestones/21-progression.md) for class
  bonuses, equipment requirements and the vitality policy.
- **Open:** production level cap, experience curve, promotion quests and point economy. Running,
  walking and other movement speeds.

## 5. Combat

- **Decided:** click on the target, auto-attack, skills with casting and cooldown, authoritative server.
- **Decided for now (milestone 15):** one click selects, a second click attacks a selected monster, and a
  second click picks up a selected drop. Players can be inspected. PvP is still open. The server uses a
  2 m melee reach between the actors' horizontal edges. Players have 100 health, strike every second and
  roll 8 to 12 damage. Both test monster kinds have 60 health, strike every 1.5 s and roll 3 to 6 damage.
  Every in-range strike hits. The timer is preserved across movement and target changes.
- **Decided for the milestone 19 encounter:** players and both existing monster kinds resolve
  physical melee with one seeded contact roll against `clamp(85 + hit − dodge, 10, 95)` percent.
  Player hit is Concentration and dodge is Dexterity. Player attack is
  `10 + floor(Strength / 2)` and defence is `floor(Strength / 2)`. Monsters author attack 10,
  defence 6, hit 10 and dodge 10. A landed strike applies at least 1 before the remaining-health
  cap, from attack plus variance (−2 to +2 for players, −1 to +2 for monsters) minus defence.
  After contact, players roll critically at `min(25, floor((Sense + floor((Concentration + 20) / 5)) / 2))`
  percent. Critical damage is 1.5 times mitigated damage rounded up. Monsters have zero critical
  chance in this fixture. A miss spends the attempt. Retaliation still starts on applied damage.
  Maximum health stays at 100 for players and 60 for monsters. Edge reach stays at 2 m, with
  the two body radii added for the shared approach and strike threshold. The authored index of 100
  gives a 20-tick basic interval for players and 30 for monsters. See the
  [approved fixture](milestones/19-attributes-combat-formulas.md) for the worked cases.
- **Decided for the milestone 20 encounter:** resolve both weapons as physical melee. Player attack
  is base attack plus half of the weapon family's primary rounded down plus its flat bonus.
  The empty hand and waystaff use Strength. The light blade uses Dexterity. Empty hand, waystaff
  and blade have edge reaches of 2.0, 2.4 and 1.6 m and strike intervals of 20, 24 and 16 ticks.
  Both body radii are added to edge reach. A legal swap preserves the target and scheduled
  strike tick. A change in reach refreshes the approach, and the next eligible attempt schedules
  another with the current interval. See [milestone 20](milestones/20-equipment-stats-and-weapon-types.md)
  for the authored inputs and worked cases.
- **Decided for the milestone 24 encounter:** the bow and crossbow add half of Dexterity
  rounded down. The stone launcher adds a quarter of Strength plus Concentration rounded
  down. The three weapons use the existing physical hit, critical and defence rules.
  Focused Strike adds its separately rounded bonus to ranged basic attacks. Shots use
  horizontal edge reach plus both body radii. Terrain can block a shot at release or before
  its scheduled arrival. The player can move, retarget, cast or swap after release without
  changing its offensive inputs. The shot ends when its shooter dies, leaves or teleports,
  or when its monster target dies, leaves play or evades. These prototypes use free shots
  until the inventory and ammunition rules of milestone 25. See [milestone 24](milestones/24-ranged-combat-and-projectiles.md)
  for timings and worked examples.
- **ROSE reference:** hit, attack, range and attack speed formulas in the reference's
  `docs/reference/combat-units.md`; a 250 ms global cooldown; elements on weapons, armor and monsters.
- **Open:** accuracy with weapon and level modifiers; elemental and magical mitigation; status effects
  (poison, slow, stun); PvP (yes, no, where?).

## 6. Skills

- **Decided for the milestone 18 encounter:** Ground Burst targets a fixed point on the ground
  within 8 m horizontally. It casts for 600 ms and deals 12 damage to up to eight living,
  vulnerable monsters whose centers are within 2.5 m, including the edge. Distance then identity
  determines priority. It needs no equipment or resource payment. Ground and reach are checked
  at start and completion. A walk, cancellation, death, teleport or departure interrupts the cast.
  A valid completion starts the 2.5 s cooldown even on empty ground. The cooldown survives respawn.
- **Decided for the milestone 23 encounter:** both origins have Ground Burst, Field Mend, Wind Step
  and Binding Thorn from entry. Active skills have individual cooldowns and a shared 250 ms cooldown
  started on valid completion, together with any mana payment. Mana starts and respawns at 24, and
  recovers 2 per second after due casts. Field Mend restores up to 16 missing health to its caster or
  another player. Wind Step adds 10% movement speed for 3 seconds. Binding Thorn deals a direct
  magical hit to one vulnerable monster, applies a 20% slow for 3 seconds and applies poison for
  3.5 seconds. The poison deals 2 damage per second and can kill. Reapplication refreshes expiry and
  source and preserves the next poison pulse. See [milestone 23](milestones/23-active-skills-and-statuses.md)
  for ranges, timing, target checks and attribution.
- **Open:** production skill counts, acquisition, ranks, resource scaling and further buffs, debuffs and heals.

## 7. Items and economy

- **Decided:** items as data; equipment as unique instances (refining, gems, durability); every transaction is
  atomic and audited.
- **Decided for the milestone 15 test encounter (D5, 2026-12-29):** both provisional monster kinds drop
  1 to 5 coins. The highest damage contributor can pick them up before the drop expires.
- **Decided for now (milestone 15):** both test monster kinds roll 1 to 5 coins per kill from their drop table.
  The drop is reserved for the highest damage contributor for 60 seconds and can be picked up within 2 m.
- **Decided for the milestone 18 encounter:** the retaliating monster also drops one waystaff, which
  follows the same reservation, reach and expiry. The bag holds eight separate items, with a main
  hand slot outside the bag. Replacing an equipped staff puts it in the vacated slot. Unequipping
  needs a free bag slot. The waystaff changes appearance and has no stat bonus.
- **Decided for the milestone 20 encounter:** the retaliating monster guarantees the waystaff
  and the aggressive monster guarantees an original light blade. Either profile can equip
  either weapon while alive and out of a cast. Each item follows the coin drops' reservation,
  reach and expiry rules. The single main hand and eight bag slots support replacement even
  when the bag is full, and unequip requires one free slot.
- **Decided for the milestone 25 encounter:** the bag has 16 shared slots. Equipment retains
  its identity and consumables, materials and ammunition use stacks with caps authored by
  definition. Pickups transfer the entire drop. A confirmed discard removes one bag entry.
  Self-use consumables include immediate health and mana recovery, food recovery on timed
  pulses and a timed haste tonic. Cooldowns can belong to an item, be shared by a group or
  be absent. Item cooldowns are independent of active skills and survive respawn.
  Bow and crossbow share one loaded arrow stack. The launcher uses its own loaded shell stack.
  Both stay loaded across weapon changes. An authorized projectile release spends one round
  and captures its attack, including the loaded definition's direct quality and scaled
  attribute contribution. A release blocked by terrain spends nothing. See the
  [milestone spec](milestones/25-consumables-stacking-and-inventory-breadth.md) for the fixture
  quantities, formulas and the behavior-based path to the full original catalog.
- **Decided for the milestone 26 encounter:** the five main-hand weapons drop with 18 to 24
  condition out of 24. An accepted basic attack has a 50% chance to spend one point. At zero the
  weapon remains held and loses its combat benefits, and basic attacks stop until repair, swap
  or unequip. Death preserves condition. Refining targets +1, +2 and +3 at 100%, 85% and 65%,
  spending 1, 2 and 3 resin respectively. A failed +2 or +3 attempt lowers the current grade by
  one and preserves the item and gem. The original Clearstone gem adds 2 hit to a usable
  weapon in a compatible socket. Repair through the bag costs one coin per six missing points,
  rounded up, and restores the same item. The equipment and drop tables carry these fixture
  parameters. See the [milestone spec](milestones/26-equipment-degree.md) for the composition and
  authored socket chances.
- **ROSE reference:** equipment refining, gems in sockets, durability, ammunition for ranged weapons, NPC shops,
  player trading, personal shops.
- **Open:** rarities; additional equipment slots; production refinement risk and item destruction; **money sources and sinks** (where
  money enters the world and where it leaves, to avoid inflation); inventory limits; a player market.

## 8. Monsters and AI

- **ROSE reference:** temperaments (passive, aggressive, pack, fearful, aggressive only while at high health),
  monster skills with cooldowns, ranged attacks, a drop table per monster.
- **Decided for now (milestone 15):** regular monsters respawn in 15 seconds with full health. Retaliating
  monsters first fight after a hit. Aggressive monsters also notice players within 8 m. Both keep their first
  valid target and fall back to the highest eligible damage contributor. Beyond their 30 m leash they return
  home immune to damage and heal on arrival.
- **Open:** monster families per biome; bosses; how drops are shared in a party.

## 9. NPCs and quests

- **Open:** quest types (kill, collect, deliver, explore); a main story or only local quests; class quests;
  rewards.

## 10. Social

- **ROSE reference:** party, chat (local, party, guild, global), trading, clan.
- **Open:** party size; sharing of experience and drops; what guilds have (bank, territory?); friends and
  messages.

## 11. Death and penalty

- **Decided for now (milestone 15):** the player returns to the spawn point after 5 seconds with full
  health and no penalty. Dead players cannot act.

- **ROSE reference:** the reference's roadmap still had this decision pending (return point and penalty).
- **Open:** is experience lost? durability? items? where does the player respawn?

## 12. Long-term content

- **Open:** what the player does at the level cap (hard dungeons, world bosses, PvP, collecting, achievements?).

## 13. Business model

- **Open:** free to play, paid, or a personal project without monetization. It affects the economy, the servers
  and design decisions (for example, whether there will be cosmetic items).

## 14. Art and sound

- **Decided:** stylized, colorful, original content; forward rendering, atmospheric sky and fog.
- **Open:** character proportions (realistic or ROSE's chibi style; milestone 6's 1.8 m capsule is provisional and
  does not answer this); a palette per biome; interface style; music style.
