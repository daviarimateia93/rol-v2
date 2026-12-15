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
- **Open:** how many regions at launch and the theme of each; biomes (forest, desert, snow...); cities and points
  of interest; the world's story; do the day and night cycle and the weather affect gameplay?

## 4. Character and progression

- **ROSE reference:** attributes (Strength, Dexterity, Intelligence, Concentration, Charm, Sense), a high level
  cap, the starting "Visitor" class and a first class chosen at level 10 (Soldier, Muse, Hawker, Dealer), a
  second class later.
- **Open:** attributes; classes and when they are chosen; level cap; experience curve (how long until the
  level cap); attribute and skill points per level.

## 5. Combat

- **Decided:** click on the target, auto-attack, skills with casting and cooldown, authoritative server.
- **ROSE reference:** hit, attack, range and attack speed formulas in the reference's
  `docs/reference/combat-units.md`; a 250 ms global cooldown; elements on weapons, armor and monsters.
- **Open:** damage and hit formulas; critical hits; dodge; status effects (poison, slow, stun); area combat; PvP
  (yes, no, where?).

## 6. Skills

- **Open:** how many skills per class; a tree with prerequisites or a linear list; cost (mana, stamina); buffs,
  debuffs and heals; how skills level up.

## 7. Items and economy

- **Decided:** items as data; equipment as unique instances (refining, gems, durability); every transaction is
  atomic and audited.
- **ROSE reference:** equipment refining, gems in sockets, durability, ammunition for ranged weapons, NPC shops,
  player trading, personal shops.
- **Open:** rarities; equipment slots; can refining fail or break the item?; **money sources and sinks** (where
  money enters the world and where it leaves, to avoid inflation); inventory limits; a player market.

## 8. Monsters and AI

- **ROSE reference:** temperaments (passive, aggressive, pack, fearful, aggressive only while at high health),
  monster skills with cooldowns, ranged attacks, a drop table per monster.
- **Open:** monster families per biome; bosses; respawn; how drops are shared in a party.

## 9. NPCs and quests

- **Open:** quest types (kill, collect, deliver, explore); a main story or only local quests; class quests;
  rewards.

## 10. Social

- **ROSE reference:** party, chat (local, party, guild, global), trading, clan.
- **Open:** party size; sharing of experience and drops; what guilds have (bank, territory?); friends and
  messages.

## 11. Death and penalty

- **ROSE reference:** the reference's roadmap still had this decision pending (return point and penalty).
- **Open:** is experience lost? durability? items? where does the player respawn?

## 12. Long-term content

- **Open:** what the player does at the level cap (hard dungeons, world bosses, PvP, collecting, achievements?).

## 13. Business model

- **Open:** free to play, paid, or a personal project without monetization. It affects the economy, the servers
  and design decisions (for example, whether there will be cosmetic items).

## 14. Art and sound

- **Decided:** stylized, colorful, original content; forward rendering, atmospheric sky and fog.
- **Open:** character proportions (realistic or ROSE's chibi style); a palette per biome; interface style; music
  style.
