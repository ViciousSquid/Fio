"""Desktop-engine Deathmatch session. All simulation stays on the logic thread.

Bots reuse Player's hull, gravity, steps and water movement. Native Monster
identity keeps hitscan, melee, projectiles and billboard rendering working.
"""
from __future__ import annotations

import collections
import copy
from dataclasses import dataclass, field
import math
import random

from plugins.api import set_flag

from .entities import DeathmatchBot, DeathmatchNode, DeathmatchSettings, DeathmatchSpawn
from .navigation import Navigation, MoverTraversal, distance
from .moving_navigation import NavigationWorld, live_centre
from .supplies import BotSupplies
from .spawning import choose_spawn
from .teams import TeamGame
from . import fuzzy
from .flight import is_air


#: Footsteps: a running fighter on the ground makes a quiet noise this often
#: (seconds), heard within this fraction of a listener's hearing range.
FOOTSTEP_INTERVAL = 0.45
FOOTSTEP_LOUDNESS = 0.35
#: How long (seconds) a heard sound is investigated before it is dropped.
HEARD_SECONDS = 3.0
#: Stuck bots: after this long without progress they sidestep for
#: SIDESTEP_SECONDS (engine.monster_ai's rule, MONSTER_SIDESTEP_AFTER /
#: _TICKS at the monsters' 30 Hz), then try their own way and re-plan.
SIDESTEP_AFTER = 0.6
SIDESTEP_SECONDS = 0.7
#: A bot this far (units) from where it last stuck is free: the next stuck
#: starts afresh. Nearer, it tries the next side (as a monster does).
SIDESTEP_CLEAR = 160.0
#: An objective route to a goal that has not moved is planned again only
#: this often (seconds); a goal that moved, or a route that failed, is
#: planned at the bots' usual half-second cadence.
ROUTE_FRESH = 3.0
#: Bots track a flying target late by this fraction of their skill's
#: reaction time (seconds): a flyer crossing the line of sight at speed is
#: hard to hit, the easier the bot the harder (Session.aim_point).
TRACK_LAG = 1.5
#: A body a bot walked into and pushed is that bot's to blame for this long
#: (seconds) after its last push: what it then hurts credits the bot.
PUSH_BLAME_SECONDS = 3.0


SKILLS = {
    # reaction seconds, aim error degrees, minimum shot interval
    "easy": (0.65, 8.0, 0.85),
    "normal": (0.35, 4.0, 0.60),
    "hard": (0.18, 1.5, 0.42),
}


def number(props, key, default, low=0.0, high=100000.0):
    try:
        value = float(props.get(key, default))
        return max(low, min(high, value)) if math.isfinite(value) else default
    except (ValueError, TypeError):
        return default


@dataclass
class Fighter:
    key: str
    name: str
    entity: object = None
    actor: object = None
    frags: int = 0
    deaths: int = 0
    alive: bool = True
    respawn_at: float = 0.0
    protected_until: float = 0.0
    target: str | None = None
    last_seen: tuple | None = None
    memory_until: float = 0.0
    visible: bool = False
    think_at: float = 0.0
    fire_at: float = 0.0
    shoot_until: float = 0.0
    route_at: float = 0.0
    #: Until when an objective route to an unmoved goal is kept unplanned.
    route_fresh: float = 0.0
    route: list = field(default_factory=list)
    strafe: float = 1.0
    stuck: float = 0.0
    jump_held: bool = False
    escape_until: float = 0.0
    escape_angle: float = 0.0
    aim_error: tuple = (0.0, 0.0)
    mode: str = "roam"
    supplies: object = None
    team: str = ""
    carrying: str | None = None
    captures: int = 0
    objective_score: int = 0
    role: str = "bot"
    peer: str | None = None
    traversal: object = None
    navigation_reason: str = ""
    spectator: bool = False
    spectator_target: str | None = None
    glasses_style: str = 'classic'
    #: The fuzzy decision made at the last think (fuzzy.Decision) and what
    #: it chose as a task (role, position) -- read by `pick` and botdebug.
    decision: object = None
    task: tuple | None = None
    #: The sound being investigated: {'pos', 'kind', 'at', 'source'}.
    heard: dict | None = None
    #: Sidestepping: {'side', 'count', 'way'} while a stuck spell lasts.
    sidestep: dict | None = None
    #: Flying bot (FCTF): zero-g Player physics while alive.
    fly: bool = False
    #: Gravity-volume tracking (engine.gravity_volumes._Tracked), made on use.
    gravity_track: object = None
    hurt_at: float = 0.0
    step_noise_at: float = 0.0


class DeathmatchSession:
    def __init__(self, logic, host=None):
        self.logic, self.host = logic, host
        #: Player kills raised off the tick (_human_hit), run by the next tick.
        self._deferred_kills = collections.deque()
        self.clock = 0.0
        self.finished = False
        self.result_winner = None
        self.reason = ""
        self.restart_requested = False
        self._restart_key = False
        self._hooks = []
        self._authored = []
        self._spawned = []
        self._removed = []
        self._human_attacker = None
        self._started = False
        self.snapshot = {}
        self.feed = []
        self.noises = []
        self.fighters = {}
        self.network = None
        #: Bodies a bot pushed: ``id(entity) -> (fighter key, until)``
        #: (engine.monster_physics; written only when a bot pushes one).
        self._pushed_bodies = {}

    @staticmethod
    def supported(logic):
        return (callable(getattr(logic, "_tick_play_mode", None))
                and getattr(logic, "trigger_runtime", None) is not None
                and getattr(logic, "collision_runtime", None) is not None
                and getattr(logic.player_runtime, "player", None) is not None)

    def start(self):
        import glm
        from engine.player import Player

        things = self.logic.editor_state.things
        self.settings = next((t for t in things if isinstance(t, DeathmatchSettings)), None)
        if self.settings is None:
            return False  # Enabling the plugin alone never changes ordinary maps.
        self.map_data = self.logic.editor_state.get_level_data()
        props = self.settings.properties
        self.game = TeamGame(self)
        self.limit = int(number(props, "frag_limit", 50, 0, 10000))
        self.duration = number(props, "time_limit", 1800, 0, 86400)
        self.delay = number(props, "respawn_delay", 3, 0.1, 30)
        self.protection = number(props, "spawn_protection", 1.5, 0, 10)
        self.rng = random.Random(int(number(props, "seed", 42, -2147483648, 2147483647)))
        self.spawns = [(tuple(t.pos), math.radians(number(t.properties, "angle", 0, -360, 360)))
                       for t in things if isinstance(t, DeathmatchSpawn)]
        self.spawn_teams = {tuple(t.pos): t.properties.get("team", "any")
                            for t in things if isinstance(t, DeathmatchSpawn)}
        rt = self.logic.player_runtime
        self.fighters["player"] = Fighter("player", "You", actor=rt.player, role="player")
        self.game.assign(self.fighters["player"], props.get("player_team", "red"))
        self._player_state = {key: copy.deepcopy(getattr(rt, key)) for key in (
            "player_health", "player_max_health", "player_armor", "player_dead")}
        combat = self.logic.combat_runtime
        self._loadout = (set(combat.weapons), combat.active_weapon, combat.player_ammo)
        self._player_pose = (tuple(rt.player.pos), rt.player.angle, rt.player.pitch)
        self.hull = (rt.player.width / 2, rt.player.height / 2, rt.player.depth / 2)
        self.nav_world = NavigationWorld(self.logic, self.hull, rt.player.step_height)
        nodes = [t for t in things if isinstance(t, DeathmatchNode)]
        # Air nodes are flyers' only: walkers never route to them.
        self.nav = Navigation([n for n in nodes if not is_air(n)],
                              project=self.navigation_point, surfaces=self.nav_world.surfaces,
                              transition=self.nav_world.transfer)
        self.flight = None
        if self.game.flying:
            # Built only when a mode with flying bots runs.
            from .flight import FlightGraph
            self.flight = FlightGraph(nodes, self.nav_world, self.logic.session_runtime.spatial_grid,
                                      rt.player.height / 2)
        # Hurt triggers (the void under an arena): bots take their damage
        # too. Static, so read once; most maps have none and pay nothing.
        from engine.brush_placement import world_bounds
        self.hurt_zones = []
        for brush in self.logic.editor_state.brushes:
            if (brush.get('is_trigger') and brush.get('trigger_action') == 'hurt'
                    and str(brush.get('trigger_activation', 'touch')).lower() != 'use'):
                lo_hi = world_bounds(brush)
                try:
                    damage = float(brush.get('hurt_amount', brush.get('damage', 10)))
                except (TypeError, ValueError):
                    damage = 10.0
                self.hurt_zones.append((tuple(lo_hi[:3]), tuple(lo_hi[3:]), damage))
        # Below the level's kill height (LogicPlayer's: under its lowest
        # geometry) a bot has left the world and dies.
        try:
            self.void_y = float(self.logic.player_runtime.kill_height())
        except Exception:
            self.void_y = -4096.0
        self._heard_cache = {}
        self._started = True
        for entity in things:
            if not isinstance(entity, DeathmatchBot):
                continue
            self._authored.append((entity, list(entity.pos), copy.deepcopy(entity.properties)))
            actor = Player(entity.pos[0], entity.pos[2])
            actor.pos = glm.vec3(entity.pos) + glm.vec3(0, actor.height / 2, 0)
            actor.kill_height = -math.inf   # The session decides a bot's void death.
            key = str(entity.properties["id"])
            self.fighters[key] = Fighter(key, entity.name, entity, actor,
                                         strafe=self.rng.choice((-1.0, 1.0)))
            self.game.assign(self.fighters[key], entity.properties.get("team", "auto"))
            # Reserved while the mode runs: stock AI must not drive these bots.
            set_flag(entity, "disabled", True)
        if not self.spawns:
            self.spawns = [(self.feet(f), f.actor.angle) for f in self.fighters.values()]
        self._install_hooks()
        self._pickup_initial = {id(p): p.properties.get("collect_collected", False)
                                for p in self.logic.prop_runtime.props}
        self.restart()
        # Physics bodies meet the bots as they meet monsters (the bots are
        # disabled monsters, which engine.monster_physics would skip): it
        # does nothing until a body moves near one.
        meet = getattr(self.logic.monster_ai, "physics", None)
        if meet is not None and hasattr(meet, "register_actors"):
            meet.register_actors(self)
        return True

    def _hook(self, obj, name, callback):
        original = getattr(obj, name)

        def wrapped(*args, **kwargs):
            return callback(original, *args, **kwargs)

        self._hooks.append((obj, name, original, wrapped))
        setattr(obj, name, wrapped)

    def _install_hooks(self):
        from .spectator import Spectators
        self.spectators = Spectators(self)
        self._hook(self.logic, "_tick_play_mode", self._engine_tick)
        self._hook(self.logic.combat_runtime, "_damage_monster", self._player_hit)
        self._hook(self.logic.monster_ai, "_apply_monster_damage", self._monster_hit)
        self._hook(self.logic.trigger_runtime, "_apply_player_damage", self._human_hit)
        self._hook(self.logic.combat_runtime, "_handle_shooting", self._player_fire)
        explosions = getattr(self.logic, "explosion_runtime", None)
        if explosions is not None:
            self._hook(explosions, "blast", self._blast)
        self.spectators.install()

    def _engine_tick(self, original, delta):
        was_dead = self.logic.player_runtime.player_dead
        riders = [(f, f.actor.ground_object, tuple(live_centre(f.actor.ground_object)))
                  for f in self.fighters.values() if f.entity is not None and f.alive
                  and f.actor.on_ground and isinstance(f.actor.ground_object, dict)
                  and (f.actor.ground_object.get('is_mover') or f.actor.ground_object.get('is_door'))]
        original(delta)
        while self._deferred_kills:
            self.kill(*self._deferred_kills.popleft())
        if not self._started:
            return
        # Native movers carry the local player. Carry the other Player
        # controllers by the same actual translation, once, before snapshots.
        import glm
        live = {id(b) for b in self.logic.editor_state.brushes}
        for fighter, support, before in riders:
            if (fighter.alive and id(support) in live and fighter.actor.on_ground
                    and fighter.actor.ground_object is support):
                fighter.actor.pos += glm.vec3(live_centre(support)) - glm.vec3(before)
                self.sync_entity_position(fighter)
        if self.network is not None:
            with self.logic.session_runtime.monster_lock:
                self.network.tick(max(0, min(float(delta), 0.1)))
            if self.network.is_client:
                if self.fighters['player'].spectator:
                    self.spectators.follow(self.fighters['player'])
                return
        # Unlike Fio's regular plugin tick, this also runs during the native
        # death screen, so the respawn clock and surviving bots keep moving.
        if (self.logic.session_runtime.world_paused or self.logic.cutscene_runtime.state
                or self.logic.interaction_runtime.level_complete_ui):
            return
        with self.logic.session_runtime.monster_lock:
            if was_dead:
                self.logic.prop_runtime._update_respawns(delta)
                self.logic.prop_runtime._update_respawn_fades(delta)
            self.step(delta)

    def _blast(self, original, centre, radius, damage, force, now=None, source=None):
        """Explosions skip disabled monsters, and the plugin's bots are
        disabled monsters: hurt and shove them here, by the engine's own
        rule (engine.explosions: falloff, wall test, push by momentum --
        the speed it gives the 20 kg standard body, so a 85 kg walker bot
        goes 20/85 as fast and a 45 kg flyer 20/45)."""
        result = original(centre, radius, damage, force, now=now, source=source)
        if not self._started or self.finished or (self.network is not None and self.network.is_client):
            return result
        import glm
        from engine.physics.rules import STANDARD_MASS
        explosions = self.logic.explosion_runtime
        grid = self.logic.session_runtime.spatial_grid
        cx, cy, cz = (float(v) for v in centre)
        attacker = self._fighter_for(source) if source is not None and hasattr(source, "properties") else None
        if source is not None and attacker is None and not hasattr(source, "properties"):
            attacker = self.fighters["player"]           # engine.explosions.BLAME_PLAYER
        for fighter in list(self.fighters.values()):
            if fighter.entity is None or not fighter.alive or fighter.spectator:
                continue
            p = fighter.actor.pos
            half = fighter.actor.height / 2
            ny = min(max(cy, float(p.y) - half), float(p.y) + half)
            d = math.dist((float(p.x), ny, float(p.z)), (cx, cy, cz))
            if d > radius or (grid is not None and not grid.has_line_of_sight(
                    glm.vec3(cx, cy, cz), glm.vec3(float(p.x), ny, float(p.z)))):
                continue
            falloff = max(0.0, 1.0 - d / radius)
            if damage > 0:
                self._damage_bot(fighter, int(round(damage * falloff)) or int(damage > 0), attacker)
            push = force * explosions.ACTOR_PUSH * falloff * STANDARD_MASS / self.mass(fighter)
            if push > 0 and fighter.alive:
                hx, hz = float(p.x) - cx, float(p.z) - cz
                flat = math.hypot(hx, hz)
                if flat > 1e-3:
                    fighter.actor.velocity.x += hx / flat * push
                    fighter.actor.velocity.z += hz / flat * push
                fighter.actor.velocity.y = max(float(fighter.actor.velocity.y),
                                               push * explosions.PLAYER_LIFT)
                fighter.actor.on_ground = False
        return result

    def _damage_bot(self, fighter, damage, attacker):
        """*damage* to the bot *fighter* through the monster damage path,
        credited to the fighter *attacker* (None: the world)."""
        entity = None if attacker is None else attacker.entity
        if attacker is not None and attacker.entity is None:
            self.logic.combat_runtime.projectile_damage_owner = 0   # credit the human
            try:
                self.logic.monster_ai._apply_monster_damage(fighter.entity, damage, attacker=None)
            finally:
                self.logic.combat_runtime.projectile_damage_owner = None
            return
        self.logic.monster_ai._apply_monster_damage(fighter.entity, damage, attacker=entity)

    # -- physics bodies (engine.monster_physics.Actors) ------------------------

    def physics_actors(self):
        """The bots and remote fighters, by their monster entity."""
        if self.network is not None and self.network.is_client:
            return {}           # the host decides who is hurt
        return {id(f.entity): f for f in self.fighters.values() if f.entity is not None}

    def physics_traits(self, fighter):
        actor = fighter.actor
        return (self.mass(fighter), 1.0 if fighter.fly else 0.0,
                actor.width / 2.0, actor.depth / 2.0, actor.stand_height / 2.0)

    def physics_centres(self, fighters):
        """Each bot's body centre: its Player controller's (along its own
        up in a gravity volume, where its billboard stands upright)."""
        return [self.centre(f) for f in fighters]

    def physics_axes(self, fighters):
        """Each fighter's up (SPRITE_UPS index) from its gravity frame;
        None while every one stands along +y."""
        if not any(f.actor.gravity_frame is not None for f in fighters):
            return None
        from engine.monster_gravity import _up_index
        return [0 if f.actor.gravity_frame is None else _up_index(f.actor.gravity_frame.down)
                for f in fighters]

    def physics_hurt(self, fighter, damage, blame, body):
        """A body hurt a bot: credited to the player if the player set it
        going (Soma's blame), else to a bot that pushed it lately, else to
        nobody (a world death)."""
        if not fighter.alive:
            return True
        if blame:
            attacker = self.fighters["player"]
        else:
            attacker = None
            pushed = self._pushed_bodies.get(id(body)) if self._pushed_bodies else None
            if pushed is not None and self.clock < pushed[1]:
                attacker = self.fighters.get(pushed[0])
        self._damage_bot(fighter, damage, attacker)     # kills through _monster_hit
        return not fighter.alive

    def physics_shove(self, fighter, offset, velocity):
        """A heavy body shoves the bot out of its way: moved now, and going
        on at the body's speed (its own physics then meets the walls)."""
        import glm
        actor = fighter.actor
        actor.pos += glm.vec3(*(float(v) for v in offset))
        speed = float((velocity @ velocity) ** 0.5)
        if speed > 0.0:
            way = glm.vec3(*(float(v) / speed for v in velocity))
            along = glm.dot(actor.velocity, way)
            if along < speed:
                actor.velocity += way * (speed - along)
        self.sync_entity_position(fighter)

    def physics_push(self, fighter, velocity):
        """Momentum shared with a light body that ran into the bot."""
        import glm
        fighter.actor.velocity += glm.vec3(*(float(v) for v in velocity))

    def physics_pushed(self, fighter, body):
        """The bot walked into *body* and pushed it: its to blame a while."""
        if self._pushed_bodies:
            clock = self.clock
            self._pushed_bodies = {k: v for k, v in self._pushed_bodies.items() if clock < v[1]}
        self._pushed_bodies[id(body)] = (fighter.key, self.clock + PUSH_BLAME_SECONDS)

    def mass(self, fighter):
        """What a bot weighs (kg): a flyer 45, a walker 85 (engine.physics.rules)."""
        from engine.physics.rules import FLYER_MASS, MONSTER_MASS
        return FLYER_MASS if fighter.fly else MONSTER_MASS

    def _player_fire(self, original):
        if self.fighters['player'].spectator:
            return
        if self.network is not None and self.network.is_client:
            import time
            combat = self.logic.combat_runtime
            if combat.shot_ready(time.perf_counter()) and not self.finished:
                self.network.fire()
                combat._last_player_shot_time = time.perf_counter()
            return
        fighter = self.fighters["player"]
        if self.finished or not fighter.alive:
            return
        import time
        if self.logic.combat_runtime.shot_ready(time.perf_counter()):
            fighter.protected_until = 0
            self.noises.append((self.clock, self.feet(fighter), fighter.key))
        return original()

    def _fighter_for(self, entity):
        if entity is None:
            return None
        return self.fighters.get(str(entity.properties.get("id", "")))

    def _can_damage(self, fighter):
        return (not self.finished and fighter.alive
                and self.clock >= fighter.protected_until)

    def _player_hit(self, original, weapon, entity):
        if self.network is not None and self.network.is_client:
            return False
        victim = self._fighter_for(entity)
        if victim is None:
            return original(weapon, entity)
        if not self._can_damage(victim) or not self.game.can_damage(self.fighters["player"], victim):
            return False
        if victim.supplies is not None:
            from dataclasses import replace
            weapon = replace(weapon, damage=self.absorb(victim, weapon.damage))
        result = original(weapon, entity)
        if entity.properties.get("dead"):
            self.kill(victim, self.fighters["player"])
        return result

    def _monster_hit(self, original, entity, damage, attacker=None):
        victim = self._fighter_for(entity)
        if victim is None:
            return original(entity, damage, attacker=attacker)
        killer = self._fighter_for(attacker) or self.projectile_attacker()
        if not self._can_damage(victim) or not self.game.can_damage(killer, victim):
            return
        result = original(entity, self.absorb(victim, damage), attacker=attacker)
        if entity.properties.get("dead"):
            self.kill(victim, killer)
        return result

    def absorb(self, fighter, damage):
        if fighter.supplies is None:
            return damage
        absorbed = min(fighter.supplies.armor, max(0, damage))
        fighter.supplies.armor -= absorbed
        return damage - absorbed

    def projectile_attacker(self):
        owner = self.logic.combat_runtime.projectile_damage_owner
        if owner == 0:
            return self.fighters["player"]
        return next((f for f in self.fighters.values() if f.entity is not None and id(f.entity) == owner), None)

    def _human_hit(self, original, damage):
        if self.network is not None and self.network.is_client:
            return
        victim = self.fighters["player"]
        if not self._can_damage(victim) or not self.game.can_damage(self._human_attacker or self.projectile_attacker(), victim):
            return
        result = original(damage)
        if self.logic.player_runtime.player_health <= 0:
            self.logic.player_runtime.player_dead = True
            killer = self._human_attacker or self.projectile_attacker()
            import threading
            from engine.monster_ai import MonsterAIThread
            if not isinstance(threading.current_thread(), MonsterAIThread):
                self.kill(victim, killer)
            else:
                # A monster's attack lands here on the MonsterAI thread,
                # holding the monster lock: kill() emits plugin events whose
                # listeners may take the tick lock, which inverts the engine's
                # lock order. The kill waits for the next tick instead.
                self._deferred_kills.append((victim, killer))
        return result

    def fire_output(self, entity, name, value=None):
        if self.logic.io_manager is not None:
            self.logic.io_manager.fire_output(entity, name, value)

    def emit(self, name, **data):
        if self.host is not None:
            self.host.emit(name, logic=self.logic, **data)

    def kill(self, victim, killer=None):
        if self.finished or not victim.alive:
            return  # Multi-pellet weapons and repeated damage count once.
        victim.alive = False
        victim.deaths += 1
        victim.respawn_at = self.clock + self.delay
        victim.target, victim.route = None, []
        victim.traversal = None
        was_carrier = victim.carrying is not None
        self.game.drop(victim)
        if killer is not None and killer is not victim:
            friendly = self.game.allies(killer, victim)
            killer.frags += -1 if friendly else 1
            if self.game.mode == "teamdeathmatch":
                self.game.scores[killer.team] += -1 if friendly else 1
            if was_carrier and not friendly:
                killer.objective_score += 2
        else:
            victim.frags -= 1
            if self.game.mode == "teamdeathmatch":
                self.game.scores[victim.team] -= 1
        if victim.entity is not None:
            # A flying bot's body stays in view and falls (Session.fall).
            victim.entity.properties.update(dead=True, hidden=not victim.fly, is_shooting=False)
        text = f"{killer.name if killer else 'World'} > {victim.name}"
        self.feed.append((self.clock + 5, text))
        self.fire_output(self.settings, "OnFrag", text)
        self.emit("deathmatch.frag", victim=victim.key,
                  killer=killer.key if killer else None)
        self.check_frag_limit()

    def check_frag_limit(self):
        if not self.limit or self.game.ctf:
            return
        values = self.game.scores.values() if self.game.enabled else (f.frags for f in self.fighters.values() if not f.spectator)
        if any(v >= self.limit for v in values):
            self.finish("Frag limit")

    def finish(self, reason):
        if self.finished:
            return
        self.finished, self.reason = True, reason
        for fighter in self.fighters.values():
            if fighter.entity is not None:
                fighter.entity.properties["is_shooting"] = False
        leaders = self.leaders()
        winner = self.game.winner() or ("Draw" if len(leaders) != 1 else leaders[0].name)
        self.result_winner = winner
        self.fire_output(self.settings, "OnMatchEnd", winner)
        self.emit("deathmatch.end", winner=winner, reason=reason)
        self.publish()

    def leaders(self):
        participants = [f for f in self.fighters.values() if not f.spectator]
        best = max((f.frags for f in participants), default=0)
        return [f for f in participants if f.frags == best]

    def restart(self):
        self.clock, self.finished, self.reason = 0.0, False, ""
        self.result_winner = None
        self.feed.clear()
        self.noises.clear()
        self.restart_requested = False
        self.game.reset()
        self.logic.combat_runtime._monster_projectiles.clear()
        for prop in self.logic.prop_runtime.props:
            if prop.properties.get("collect_collected") and not self._pickup_initial.get(id(prop), False):
                self.logic.prop_runtime.respawn_prop(prop)
        # Mark everyone out before selecting spawns, then reserve each spawn
        # with the fighters already placed there.
        for fighter in self.fighters.values():
            fighter.alive = False
            fighter.frags = fighter.deaths = 0
        for fighter in self.fighters.values():
            self.respawn(fighter)
        self.fire_output(self.settings, "OnMatchStart")
        self.emit("deathmatch.start")
        self.publish()

    def feet(self, fighter):
        p = fighter.actor.pos
        frame = getattr(fighter.actor, "gravity_frame", None)
        if frame is not None:
            # Stood along a gravity volume's up: the feet lie along its down.
            d, h = frame.down, fighter.actor.height / 2
            return (float(p[0]) + d[0] * h, float(p[1]) + d[1] * h, float(p[2]) + d[2] * h)
        return (float(p[0]), float(p[1]) - fighter.actor.height / 2, float(p[2]))

    def centre(self, fighter):
        p = fighter.actor.pos
        return (float(p[0]), float(p[1]), float(p[2]))

    def sync_entity_position(self, fighter):
        """Centre the billboard above the controller's feet, using its own size."""
        from engine.entity_table import sprite_size
        x, y, z = self.feet(fighter)
        fighter.entity.pos = [x, y + sprite_size(fighter.entity)[1] / 2, z]

    def eye(self, fighter):
        p = fighter.actor.pos
        frame = getattr(fighter.actor, "gravity_frame", None)
        if frame is not None:
            u, h = frame.up, fighter.actor.camera_height
            return (float(p[0]) + u[0] * h, float(p[1]) + u[1] * h, float(p[2]) + u[2] * h)
        return (float(p[0]), float(p[1]) + fighter.actor.camera_height, float(p[2]))

    def spawn_choice(self, fighter):
        return choose_spawn(self, fighter)

    def respawn(self, fighter):
        if fighter.spectator:
            return
        import glm
        pos, angle = self.spawn_choice(fighter)
        fighter.actor.set_ducked(False)
        fighter.actor.pos = glm.vec3(pos) + glm.vec3(0, fighter.actor.height / 2, 0)
        fighter.actor.velocity = glm.vec3(0)
        fighter.actor.angle, fighter.actor.pitch = angle, 0.0
        fighter.actor.on_ground = False
        fighter.alive = True
        fighter.protected_until = self.clock + self.protection
        fighter.target, fighter.last_seen, fighter.route = None, None, []
        fighter.think_at = self.clock + self.rng.uniform(0, 0.15)
        fighter.fire_at = self.clock + 0.5
        fighter.shoot_until = 0.0
        fighter.memory_until = fighter.route_at = fighter.route_fresh = fighter.stuck = 0.0
        fighter.escape_until = 0.0
        fighter.sidestep = fighter.heard = fighter.decision = fighter.task = None
        was_flying = fighter.fly
        fighter.fly = self.game.flying and fighter.role == "bot" and fighter.entity is not None
        fighter.hurt_at = fighter.step_noise_at = 0.0
        fighter.traversal, fighter.navigation_reason = None, ""
        fighter.jump_held = False
        fighter.mode, fighter.visible = "roam", False
        if fighter.entity is None:
            rt = self.logic.player_runtime
            rt.player_dead, rt.player_health, rt.player_armor = False, rt.player_max_health, 0
            fighter.actor.set_ducked(False)
            self.give_loadout()
        else:
            fighter.supplies = BotSupplies(self, fighter)
            if fighter.role == "remote":
                fighter.supplies.weapons = {"gun1", "gun2"}
                fighter.supplies.ammo = 24
                fighter.fire_at = self.clock
            self.sync_entity_position(fighter)
            fighter.entity.properties.update(
                health=int(number(fighter.entity.properties, "max_health", 100, 1, 10000)),
                dead=False, hidden=False, disabled=True, is_shooting=False)
        meet = getattr(self.logic.monster_ai, "physics", None)
        if fighter.fly != was_flying and meet is not None and getattr(meet, "actors", None) is self:
            meet.actors_changed()           # it weighs and moves otherwise now
        self.emit("deathmatch.respawn", fighter=fighter.key)

    def give_loadout(self):
        combat = self.logic.combat_runtime
        for item_id in ("gun2", "gun1"):
            item = combat.items.resolve(item_id)
            if item is not None and item.weapon is not None:
                combat.give_weapon(item)
        combat.player_ammo = max(combat.player_ammo, 24)

    def add_bot(self, name=None, skill="normal", team="auto"):
        """Called with the tick and monster locks held by the console handler."""
        from engine.player import Player
        existing = {f.name.casefold() for f in self.fighters.values()}
        if name is None:
            index = 1
            while f"Bot {index}".casefold() in existing:
                index += 1
            name = f"Bot {index}"
        if not name.strip() or len(name) > 48:
            return "Bot names must contain 1–48 characters."
        if name.casefold() in existing:
            return f"A participant named {name} already exists."
        entity = DeathmatchBot(properties={"name": name, "skill": skill})
        actor = Player(0, 0)
        actor.kill_height = -math.inf
        key = entity.properties["id"]
        fighter = Fighter(key, name, entity, actor, strafe=self.rng.choice((-1.0, 1.0)))
        self.fighters[key] = fighter
        self.game.assign(fighter, team)
        self._spawned.append(entity)
        self.logic.editor_state.things.append(entity)
        self.respawn(fighter)
        self.logic.world_runtime.build_entity_caches()
        self.emit("entity_spawned", entity=entity, by="deathmatch")
        self.publish()
        return f"Added {name} ({skill})."

    def remove_bot(self, name=None, *, allow_remote=False):
        bots = [f for f in self.fighters.values() if f.entity is not None and (allow_remote or f.role == "bot")]
        if not bots:
            return "No bots to remove."
        if name is None:
            fighter = bots[-1]
        else:
            matches = [f for f in bots if f.key == name or f.name.casefold() == name.casefold()]
            if not matches:
                return f"No bot named {name}."
            if len(matches) != 1:
                return "Several bots have that name; use the bot's entity ID."
            fighter = matches[0]
        entity = fighter.entity
        self.game.drop(fighter)
        scene = self.logic.editor_state.things
        if entity in scene:
            if entity not in self._spawned:
                # Restore authored membership and order when Play ends.
                self._removed.append((entity, scene.index(entity)))
            scene.remove(entity)
        self.fighters.pop(fighter.key)
        self.noises = [n for n in self.noises if n[2] != fighter.key]
        for other in self.fighters.values():
            if other.target == fighter.key:
                other.target, other.last_seen, other.route = None, None, []
                other.visible = False
        self.logic.world_runtime.build_entity_caches()
        self.publish()
        return f"Removed {fighter.name}."

    def set_frag_limit(self, value):
        self.limit = value
        if not self.finished:
            self.check_frag_limit()
        self.publish()
        return "Frag limit: unlimited." if value == 0 else f"Frag limit: {value}."

    def visible_points(self, start, end):
        import glm
        offset = glm.vec3(end) - glm.vec3(start)
        reach = glm.length(offset)
        if reach < 0.01:
            return True
        combat = self.logic.combat_runtime
        dist, _ = combat._trace_brushes(self.logic.collision_runtime.collision_rows(),
                                       glm.vec3(start), offset / reach, reach)
        return dist >= reach - 0.1

    def clear(self, start, end):
        """Conservative full-hull corridor, including current movers/doors.

        This is a flat waypoint planner. Physics still handles slopes/steps;
        Marker heights are projected separately; walking segments must have
        supporting floors and must never be authored across drops.
        """
        return self.nav_world.clear(start, end)

    def walkable(self, start, end):
        return self.nav_world.walkable(start, end)

    def navigation_point(self, marker, reference):
        return self.nav_world.project(marker, reference)

    def plan_route(self, fighter, goal):
        route = self.nav.route(self.feet(fighter), goal, self.walkable)
        fighter.navigation_reason = '' if route else self.nav_world.blocker(self.feet(fighter), goal)
        return route

    def follow_route(self, fighter, route, radius=36):
        self.nav.advance(route, self.feet(fighter), self.walkable, default_radius=radius)
        if not route:
            if fighter.navigation_reason:
                fighter.mode = 'waiting for route'
            return None
        point = route[0]
        if isinstance(point, MoverTraversal):
            fighter.traversal = point
            point.route = route
            return self.traversal_target(fighter)
        if self.walkable(self.feet(fighter), point):
            fighter.navigation_reason = ""
            return point
        fighter.navigation_reason = self.nav_world.blocker(self.feet(fighter), point)
        fighter.mode = 'waiting for route'
        route.clear()
        fighter.route_at = self.clock + 0.25
        return None

    def traversal_target(self, fighter):
        action = fighter.traversal
        mover, pos = action.mover, self.feet(fighter)
        name = mover.get('name') or 'platform'
        if (not any(b is mover for b in self.logic.editor_state.brushes)
                or mover.get('hidden') or mover.get('disabled')):
            fighter.traversal = None
            action.route.clear()
            fighter.route_at = self.clock
            fighter.navigation_reason = 'Mover no longer available; replanning'
            return None
        aboard = fighter.actor.on_ground and fighter.actor.ground_object is mover
        if aboard and action.stage not in ('disembark',):
            action.stage = 'ride'
        if action.stage == 'approach':
            if math.hypot(pos[0]-action.landing[0], pos[2]-action.landing[2]) > 12:
                fighter.mode = 'approaching mover'
                return action.landing if self.walkable(pos, action.landing) else None
            action.stage = 'wait'
        current = tuple(live_centre(mover))
        standing = (current[0]+action.offset[0], current[1]+mover['size'][1]/2,
                    current[2]+action.offset[2])
        if action.stage in ('wait', 'board'):
            near_stop = (abs(current[1]-action.board[1]) <= fighter.actor.step_height+1
                         and math.hypot(current[0]-action.board[0], current[2]-action.board[2]) <= 32)
            if near_stop and self.walkable(pos, standing):
                action.stage = 'board'
                fighter.mode = 'boarding mover'
                fighter.navigation_reason = f'Boarding {name}'
                return standing
            fighter.mode = 'waiting for mover'
            fighter.navigation_reason = f'Waiting for {name} at the boarding stop'
            return None
        if action.stage == 'ride':
            if not aboard and fighter.actor.on_ground:
                fighter.traversal = None
                action.route.clear()
                fighter.route_at = self.clock
                fighter.navigation_reason = 'Left mover before destination; replanning'
                return None
            if self.walkable(pos, action.target):
                action.stage = 'disembark'
            else:
                fighter.mode = 'riding mover'
                fighter.navigation_reason = f'Riding {name}; waiting for a supported exit'
                return standing if math.hypot(pos[0]-standing[0], pos[2]-standing[2]) > 6 else None
        if action.stage == 'disembark':
            if not aboard and abs(pos[1]-action.target[1]) <= 2:
                fighter.traversal = None
                if action.route and action.route[0] is action:
                    action.route.pop(0)
                fighter.navigation_reason = f'Disembarked from {name}'
                return None
            if self.walkable(pos, action.target):
                fighter.mode = 'leaving mover'
                return action.target
            if aboard:
                action.stage = 'ride'
                fighter.navigation_reason = self.nav_world.blocker(pos, action.target)
            return None

    def health(self, fighter):
        return (self.logic.player_runtime.player_health if fighter.entity is None
                else fighter.entity.properties["health"])

    def perceive(self, fighter):
        props = fighter.entity.properties
        vision = number(props, "vision_range", 1800, 64, 10000)
        half_fov = math.radians(number(props, "field_of_view", 160, 30, 360)) / 2
        seen = []
        for other in self.fighters.values():
            if other is fighter or not other.alive or self.game.allies(fighter, other):
                continue
            dist = distance(self.eye(fighter), self.eye(other))
            if dist > vision:
                continue
            delta = (other.actor.pos[0] - fighter.actor.pos[0],
                     other.actor.pos[2] - fighter.actor.pos[2])
            heading = math.atan2(delta[0], delta[1])
            angle = abs((heading - fighter.actor.angle + math.pi) % (2 * math.pi) - math.pi)
            if angle > half_fov and dist > 180:
                continue
            if self.visible_points(self.eye(fighter), self.eye(other)):
                # Keep a visible opponent unless another is substantially nearer.
                seen.append((dist * (0.70 if other.key == fighter.target else 1), other.key))
        fighter.visible = bool(seen)
        if seen:
            _, key = min(seen)
            target = self.fighters[key]
            if key != fighter.target:
                fighter.fire_at = max(fighter.fire_at, self.clock + self.skill(fighter)[0])
            fighter.target, fighter.last_seen = key, self.feet(target)
            fighter.memory_until = self.clock + 4.0
            fighter.heard = None
            error = self.skill(fighter)[1]
            fighter.aim_error = (math.radians(self.rng.uniform(-error, error)),
                                 math.radians(self.rng.uniform(-error, error)))
        elif self.clock >= fighter.memory_until:
            fighter.target = None
            fighter.last_seen = None
            heard = self.hear(fighter)
            if heard is not None:
                pos, kind, source = heard
                fighter.last_seen, fighter.memory_until = pos, self.clock + HEARD_SECONDS
                fighter.heard = dict(pos=pos, kind=kind, at=self.clock, source=source)
                # Turn toward the sound to investigate it.
                fighter.actor.angle = math.atan2(pos[0] - fighter.actor.pos[0],
                                                 pos[2] - fighter.actor.pos[2])
            elif fighter.heard is not None and self.clock - fighter.heard["at"] > HEARD_SECONDS:
                fighter.heard = None

    # -- hearing ------------------------------------------------------------

    def hear(self, fighter):
        """``(pos, kind, source)`` of the nearest sound *fighter* hears now,
        or None: bot and player gunfire and footsteps (``self.noises``) and
        the engine's own noises (player shots, explosions, splashes:
        LogicCombat's noise events), within the bot's hearing range times
        the sound's loudness, and only where the sound carries
        (engine.monster_alert.sound_reaches over the SpatialGrid line of
        sight: walls block it, an open doorway lets it through). Each sound
        is tested once per listener (``_heard_cache``)."""
        hearing = number(fighter.entity.properties, "hearing_range", 1000, 0, 10000)
        if hearing <= 0:
            return None
        listener = self.eye(fighter)
        candidates = []
        for noise in self.noises:
            at, pos, source = noise[0], noise[1], noise[2]
            if source == fighter.key or self.clock - at >= 1.5:
                continue
            loud = noise[3] if len(noise) > 3 else 1.0
            kind = noise[4] if len(noise) > 4 else "gunfire"
            d = distance(pos, listener)
            if d < hearing * loud:
                candidates.append((d, ("n", at, source), pos, kind, source))
        combat = self.logic.combat_runtime
        if getattr(combat, "_gunfire_events", None):
            for event in combat.get_recent_noise_events(max_age=1.5):
                pos = tuple(event["pos"])
                d = distance(pos, listener)
                if d < hearing * float(event.get("loudness", 1.0)):
                    kind = "explosion" if "explo" in str(event.get("source", "")) else str(event.get("source", "noise"))
                    candidates.append((d, ("e", event["time"], kind), pos, kind, "player"))
        if not candidates:
            return None
        candidates.sort(key=lambda c: c[0])
        grid = self.logic.session_runtime.spatial_grid
        for _, identity, pos, kind, source in candidates:
            key = (identity, fighter.key)
            carried = self._heard_cache.get(key)
            if carried is None:
                carried = self._heard_cache[key] = self.sound_reaches(pos, listener, grid)
            if carried:
                return tuple(pos), kind, source
        return None

    def sound_reaches(self, source, point, grid=None):
        from engine.monster_alert import sound_reaches
        grid = grid if grid is not None else self.logic.session_runtime.spatial_grid
        if grid is None:
            return True
        return sound_reaches(grid.has_line_of_sight, source, point)

    def footsteps(self, fighter, dt):
        """A running fighter on the ground makes a quiet noise now and then."""
        actor = fighter.actor
        if (not actor.on_ground or fighter.fly or self.clock < fighter.step_noise_at
                or math.hypot(actor.velocity.x, actor.velocity.z) < 150):
            return
        fighter.step_noise_at = self.clock + FOOTSTEP_INTERVAL
        self.noises.append((self.clock, self.feet(fighter), fighter.key, FOOTSTEP_LOUDNESS, "footsteps"))

    # -- fuzzy decisions ----------------------------------------------------

    def fuzzy_inputs(self, fighter):
        """One crisp input row (fuzzy.INPUTS) from what the bot holds now."""
        maximum = number(fighter.entity.properties, "max_health", 100, 1)
        target = self.fighters.get(fighter.target)
        here = self.feet(fighter)
        if target is not None and target.alive:
            enemy_dist = distance(here, self.feet(target))
        elif fighter.last_seen is not None:
            enemy_dist = distance(here, fighter.last_seen)
        else:
            enemy_dist = fuzzy.FAR
        seen = 1.0 if fighter.visible else 0.5 if fighter.last_seen is not None else 0.0
        game = self.game
        flag_taken = carrier_dist = 0.0
        carrier_dist = enemy_flag = fuzzy.FAR
        if game.ctf and fighter.team in game.flags:
            own = game.flags[fighter.team]
            flag_taken = 1.0 if own.state != "home" else 0.0
            thief = self.fighters.get(own.carrier)
            if thief is not None:
                carrier_dist = distance(here, self.feet(thief))
            enemy = next(f for t, f in game.flags.items() if t != fighter.team)
            enemy_flag = distance(here, enemy.pos)
        ratio = 1.0
        if game.enabled and fighter.team:
            allies = sum(f.alive and not f.spectator and f.team == fighter.team for f in self.fighters.values())
            enemies = sum(f.alive and not f.spectator and f.team not in ("", fighter.team) for f in self.fighters.values())
            ratio = allies / enemies if enemies else 2.0
        supplies = fighter.supplies
        return fuzzy.row(
            health=self.health(fighter) / maximum, ammo=supplies.ammo, armor=supplies.armor,
            enemy_dist=enemy_dist, enemy_seen=seen,
            supply=1.0 if supplies.target is not None else 0.0,
            carrying=1.0 if fighter.carrying else 0.0, flag_taken=flag_taken,
            carrier_dist=carrier_dist, enemy_flag=enemy_flag, team_ratio=ratio,
            heard=1.0 if fighter.heard is not None and not fighter.visible else 0.0,
            ctf=1.0 if game.ctf else 0.0)

    def decide(self, fighters):
        """One fuzzy evaluation for *fighters*: the rule loop for a few, one
        NumPy batch for many (fuzzy.FUZZY_VECTOR_FROM)."""
        if not fighters:
            return
        rows = [self.fuzzy_inputs(f) for f in fighters]
        skills = [fuzzy.skill_index(f.entity.properties.get("skill", "normal")) for f in fighters]
        for fighter, decision in zip(fighters, fuzzy.evaluate(rows, skills)):
            fighter.decision = decision
            fighter.task = self.game.task(fighter)

    def think(self, fighter):
        self.perceive(fighter)
        fighter.think_at = self.clock + 0.15
        if self.rng.random() < 0.12:
            fighter.strafe *= -1

    def aim_point(self, fighter, target):
        """Where *fighter* aims at *target*: its eye -- or, for a flying
        target, where its eye was the bot's reaction time ago, as tracking
        lags a flyer's 3D flight (TRACK_LAG of the skill's reaction). A
        walking target is aimed at as it stands."""
        eye = self.eye(target)
        if not target.fly:
            return eye
        lag = self.skill(fighter)[0] * TRACK_LAG
        v = target.actor.velocity
        return (eye[0] - float(v.x) * lag, eye[1] - float(v.y) * lag, eye[2] - float(v.z) * lag)

    def aggression(self, fighter):
        return fighter.decision.aggression if fighter.decision is not None else 0.5

    def skill(self, fighter):
        return SKILLS.get(str(fighter.entity.properties.get("skill", "normal")).lower(), SKILLS["normal"])

    # -- movement -------------------------------------------------------------

    def move_actor(self, fighter, dt, move, jump=False, crouch=False, zero_g=False, gravity=None,
                   sprint=False):
        """One Player physics tick for a bot's controller: in a gravity
        volume through the engine's own framed step (engine.gravity_frame:
        walls and ceilings become floors, zero-g floats), else plain."""
        actor = fighter.actor
        logic = self.logic
        args = (dt, move, jump, crouch, logic.collision_runtime._collision_brushes_cache,
                logic.mover_runtime._mover_brush_list, logic.mover_runtime._door_brush_list,
                logic.world_runtime.terrain)
        kwargs = dict(spatial_grid=logic.session_runtime.spatial_grid, sprint=sprint)
        volumes = getattr(logic, "gravity_runtime", None)
        if volumes is None or not volumes.active:
            if actor.gravity_frame is None:
                actor.update(*args, zero_g=zero_g, gravity=gravity, **kwargs)
                return
        from engine.gravity_frame import step_player
        from engine.gravity_volumes import AFFECTS_PLAYER, WORLD, _Tracked
        from engine.physics import world_gravity
        if volumes is None or not volumes.active:
            state = WORLD
        else:
            if fighter.gravity_track is None or fighter.gravity_track.owner is not actor:
                fighter.gravity_track = _Tracked(actor)
            p = actor.pos
            state = volumes.tracked_gravity(fighter.gravity_track, float(p.x), float(p.y), float(p.z),
                                            dt, AFFECTS_PLAYER)[0]
        base = world_gravity(logic.session_runtime.physics_world) if gravity is None else gravity

        def update(frame, floating, scaled):
            actor.update(*args, gravity=scaled, frame=frame, zero_g=floating or zero_g, **kwargs)

        moving = tuple(logic.mover_runtime._mover_brush_list or ()) + tuple(
            logic.mover_runtime._door_brush_list or ())
        step_player(actor, state, dt, base, update, grid=kwargs["spatial_grid"], moving=moving)

    def gravity_down(self, point):
        """The down of the gravity volume at *point*, or None (the world's)."""
        volumes = getattr(self.logic, "gravity_runtime", None)
        if volumes is None or not volumes.active:
            return None
        state = volumes.gravity_at(float(point[0]), float(point[1]), float(point[2]))
        if state is None or state.volume is None or state.zero_g:
            return None
        down = tuple(float(v) for v in state.down)
        return None if down == (0.0, -1.0, 0.0) else down

    def heading_to(self, fighter, point):
        """The yaw toward *point*, in the bot's own gravity frame."""
        here = fighter.actor.pos
        dx, dy, dz = point[0] - here[0], point[1] - here[1], point[2] - here[2]
        frame = fighter.actor.gravity_frame
        if frame is not None:
            dx, dy, dz = frame.to_local(dx, dy, dz)
        return math.atan2(dx, dz)

    def planar(self, fighter, a, b):
        """Distance from *a* to *b* across the bot's floor plane."""
        dx, dy, dz = b[0] - a[0], b[1] - a[1], b[2] - a[2]
        frame = fighter.actor.gravity_frame
        if frame is not None:
            dx, dy, dz = frame.to_local(dx, dy, dz)
        return math.hypot(dx, dz)

    def update_bot(self, fighter, dt):
        import glm
        if self.clock >= fighter.think_at:
            self.think(fighter)
            self.decide([fighter])
        if fighter.fly:
            self.update_flyer(fighter, dt)
            return
        if fighter.actor.gravity_frame is not None:
            self.update_framed(fighter, dt)
            return
        target = self.fighters.get(fighter.target)
        visible = (fighter.visible and target is not None and target.alive
                   and self.visible_points(self.eye(fighter), self.eye(target)))
        pos = self.feet(fighter)
        supply_goal = fighter.supplies.goal(visible)
        objective = self.game.objective(fighter)
        retreat = self.health(fighter) < number(fighter.entity.properties, "max_health", 100, 1) * 0.3
        decision = fighter.decision
        if decision is None:
            use_supply = supply_goal is not None
            use_objective = objective is not None
        else:
            # The fuzzy goal picks the branch; in the crisp limit the rules
            # keep the historical order (supply, objective, fight, roam).
            choice = decision.goal
            use_supply = supply_goal is not None and choice in ("retreat", "resupply", "roam", "investigate")
            # An attacker or a carrier keeps to the flag when it sees an
            # enemy, shooting as it goes (the objective branch aims and
            # fires at a visible enemy): stopping to duel at every doorway
            # kept the flags out of reach.
            committed = fighter.task is not None and fighter.task[0] in ("attack", "carry")
            use_objective = (objective is not None and not use_supply
                             and (committed or choice in ("objective", "chase", "roam", "investigate")
                                  or not visible))
            retreat = retreat or (choice == "retreat" and visible)
        aggression = self.aggression(fighter)
        fighter.mode = "retreat" if retreat and visible else "fight" if visible else "search" if fighter.last_seen else "roam"
        goal = fighter.last_seen
        if fighter.traversal is not None:
            waypoint = self.traversal_target(fighter)
            move = glm.vec3(0)
            if waypoint is not None:
                fighter.actor.angle = math.atan2(waypoint[0]-pos[0], waypoint[2]-pos[2])
                fighter.actor.pitch = 0
                move.z = 1 if math.hypot(waypoint[0]-pos[0], waypoint[2]-pos[2]) > 4 else 0
        elif use_supply:
            fighter.mode = "resupply"
            supply_goal = self.follow_route(fighter, fighter.supplies.route, 30)
            fighter.actor.angle = math.atan2(supply_goal[0] - pos[0], supply_goal[2] - pos[2]) if supply_goal else fighter.actor.angle
            fighter.actor.pitch = 0
            prop = fighter.supplies.target
            if prop is not None and distance(self.eye(fighter), prop.pos) < 80:
                delta = glm.vec3(prop.pos) - glm.vec3(self.eye(fighter))
                fighter.actor.pitch = math.atan2(delta.y, math.hypot(delta.x, delta.z))
            move = glm.vec3(0, 0, 1) if supply_goal is not None and distance(pos, supply_goal) > 8 else glm.vec3(0)
        elif use_objective:
            fighter.mode = "flag carrier" if fighter.carrying else "objective"
            if self.clock >= fighter.route_at:
                end = fighter.route[-1] if fighter.route else None
                if (end is not None and self.clock < fighter.route_fresh
                        and not isinstance(end, MoverTraversal) and distance(end, objective) <= 64):
                    # Still the way to the same place: a walk is not planned
                    # again until the route is stale (doors and movers on it
                    # are tested as it is followed).
                    fighter.route_at = self.clock + 0.5
                else:
                    fighter.route = self.plan_route(fighter, objective)
                    fighter.route_at = self.clock + 0.5
                    fighter.route_fresh = self.clock + ROUTE_FRESH
            waypoint = self.follow_route(fighter, fighter.route, 25)
            move = glm.vec3(0)
            if waypoint is not None:
                if visible:
                    offset = glm.vec3(self.aim_point(fighter, target)) - glm.vec3(self.eye(fighter))
                    fighter.actor.angle = math.atan2(offset.x, offset.z) + fighter.aim_error[0]
                    fighter.actor.pitch = math.atan2(offset.y, math.hypot(offset.x, offset.z)) + fighter.aim_error[1]
                    if self.clock >= fighter.fire_at:
                        self.fire_bot(fighter)
                else:
                    fighter.actor.angle = math.atan2(waypoint[0] - pos[0], waypoint[2] - pos[2])
                    fighter.actor.pitch = 0
                heading = math.atan2(waypoint[0] - pos[0], waypoint[2] - pos[2]) - fighter.actor.angle
                move = glm.vec3(math.sin(heading), 0, math.cos(heading))
        elif visible:
            goal = self.feet(target)
            # Face the opponent while strafing/backpedalling.
            offset = glm.vec3(self.aim_point(fighter, target)) - glm.vec3(self.eye(fighter))
            yaw = math.atan2(offset.x, offset.z) + fighter.aim_error[0]
            turn = (yaw - fighter.actor.angle + math.pi) % (2 * math.pi) - math.pi
            fighter.actor.angle += max(-dt * 6, min(dt * 6, turn))
            fighter.actor.pitch = math.atan2(offset.y, math.hypot(offset.x, offset.z)) + fighter.aim_error[1]
            # Aggression (fuzzy) bends the preferred range and the strafe;
            # 0.5, the undecided value, keeps the authored numbers.
            preferred = number(fighter.entity.properties, "preferred_range", 480, 100, 2000) * (1.25 - 0.5 * aggression)
            forward = -0.8 if retreat or distance(pos, goal) < preferred * 0.6 else 1.0 if distance(pos, goal) > preferred else 0.0
            move = glm.vec3((0.6 + 0.4 * aggression) * fighter.strafe, 0, forward)
            if self.clock >= fighter.fire_at and abs(turn) < 0.15:
                self.fire_bot(fighter)
        else:
            fighter.actor.pitch = 0
            if goal is None and self.nav.points:
                if not fighter.route or self.clock >= fighter.route_at:
                    name = self.rng.choice(list(self.nav.points))
                    options = self.nav.options(name, pos)
                    goal = self.rng.choice(options) if options else None
                else:
                    goal = fighter.route[-1]
            if goal is not None and (self.clock >= fighter.route_at or not fighter.route):
                fighter.route = self.plan_route(fighter, goal)
                fighter.route_at = self.clock + 1.0
            waypoint = self.follow_route(fighter, fighter.route)
            move = glm.vec3(0)
            if waypoint is not None:
                nxt = waypoint
                fighter.actor.angle = math.atan2(nxt[0] - pos[0], nxt[2] - pos[2])
                move.z = 1.0
            elif goal is None:
                # Maps without authored waypoints still get local exploration.
                fighter.actor.angle += dt * 0.35 * fighter.strafe
                move.z = 1.0
        old = glm.vec3(fighter.actor.pos)
        if self.clock < fighter.escape_until and fighter.traversal is None and fighter.sidestep:
            # Sidestepping: across the way it wanted (engine.monster_ai's
            # _side_direction), then its own way again.
            way = fighter.sidestep["way"]
            fighter.actor.angle = math.atan2(way[0], way[2])
            move = glm.vec3(0, 0, 1)
        if fighter.actor.on_ground and glm.length(move) > 0:
            forward = glm.vec3(math.sin(fighter.actor.angle), 0, math.cos(fighter.actor.angle))
            side = glm.vec3(math.cos(fighter.actor.angle), 0, -math.sin(fighter.actor.angle))
            predicted = glm.vec3(pos) + (forward*move.z+side*move.x)*max(8, dt*fighter.actor.speed)
            if not self.walkable(pos, predicted):
                move = glm.vec3(0)
        jump = fighter.stuck > SIDESTEP_AFTER and not fighter.jump_held and fighter.traversal is None
        self.move_actor(fighter, dt, move, jump)
        fighter.jump_held = jump
        travelled = math.hypot(fighter.actor.pos.x - old.x, fighter.actor.pos.z - old.z)
        self.track_stuck(fighter, dt, glm.length(move) > 0.1 and travelled < dt * 15, flyer=False)
        self.after_move(fighter, dt)

    def track_stuck(self, fighter, dt, blocked, flyer):
        """Sidestep when stuck, then route around (engine.monster_ai's rule
        for monsters, timed for the bots' tick): SIDESTEP_AFTER seconds
        without progress start a sidestep of SIDESTEP_SECONDS to one side
        (MonsterAI._side_direction: a walker left/right, a flyer up, down,
        left, right); a sidestep that is itself blocked turns to the next
        side. Each sidestep drops the route so the planner finds a way round."""
        import glm
        fighter.stuck = fighter.stuck + dt if blocked else 0
        rec = fighter.sidestep
        if rec is not None and self.clock >= fighter.escape_until and not blocked:
            # Free again once it has really got away from where it stuck;
            # back at the same spot the next sidestep tries the next side.
            p = fighter.actor.pos
            if math.dist((p.x, p.y, p.z), rec["at"]) > SIDESTEP_CLEAR:
                fighter.sidestep = None
        if fighter.stuck <= SIDESTEP_AFTER:
            return
        if fighter.supplies.target is not None:
            fighter.supplies.avoid_until[id(fighter.supplies.target)] = self.clock + 3
            fighter.supplies.target, fighter.supplies.route = None, []
        rec = fighter.sidestep
        if rec is None:
            rec = dict(side=0 if fighter.strafe > 0 else 1, count=0, way=(0.0, 0.0, 1.0))
            a, p = fighter.actor.angle, (fighter.actor.pitch if flyer else 0.0)
            rec["wanted"] = (math.sin(a) * math.cos(p), math.sin(p), math.cos(a) * math.cos(p))
        else:
            rec["side"] = (rec["side"] + 1) % (4 if flyer else 2)
        rec["count"] += 1
        p = fighter.actor.pos
        rec["at"] = (p.x, p.y, p.z)
        wanted = glm.vec3(*rec["wanted"])
        side_of = getattr(getattr(self.logic, "monster_ai", None), "_side_direction", None)
        if side_of is not None:
            way = side_of(wanted, rec["side"], flyer)
        else:
            lateral = glm.normalize(glm.vec3(-wanted.z, 0, wanted.x))
            way = lateral if rec["side"] % 2 == 0 else -lateral
        rec["way"] = (float(way.x), float(way.y), float(way.z))
        fighter.sidestep = rec
        fighter.escape_angle = math.atan2(rec["way"][0], rec["way"][2])
        fighter.escape_until = self.clock + SIDESTEP_SECONDS
        fighter.route.clear()
        fighter.route_at = self.clock + 0.5
        fighter.stuck = 0

    def after_move(self, fighter, dt):
        self.sync_entity_position(fighter)
        fighter.supplies.collect_nearby()
        self.footsteps(fighter, dt)
        if self.hurt_zones and fighter.alive:
            self.hurt(fighter)
        if fighter.alive and fighter.actor.pos.y < self.void_y:
            self.kill(fighter)

    def hurt(self, fighter):
        """A bot inside a hurt trigger takes its damage, at the trigger's
        cadence (LogicTriggers.HURT_INTERVAL)."""
        if self.clock < fighter.hurt_at:
            return
        p = fighter.actor.pos
        for lo, hi, damage in self.hurt_zones:
            if lo[0] <= p.x <= hi[0] and lo[1] <= p.y <= hi[1] and lo[2] <= p.z <= hi[2]:
                fighter.hurt_at = self.clock + float(getattr(self.logic.trigger_runtime, "HURT_INTERVAL", 1.0))
                self.logic.monster_ai._apply_monster_damage(fighter.entity, int(damage), attacker=None)
                if fighter.entity.properties.get("dead") or fighter.entity.properties.get("health", 1) <= 0:
                    self.kill(fighter)
                return

    def update_framed(self, fighter, dt):
        """A walker stood along a gravity volume's up (on a wall, on a
        ceiling): it steers in its own frame straight at its goal (the
        authored waypoint graph is world-up only), shooting what it sees."""
        import glm
        target = self.fighters.get(fighter.target)
        visible = (fighter.visible and target is not None and target.alive
                   and self.visible_points(self.eye(fighter), self.eye(target)))
        goal = self.game.objective(fighter) or fighter.last_seen
        if goal is None and fighter.route:
            goal = fighter.route[-1]
        move = glm.vec3(0)
        fighter.mode = "framed"
        if goal is not None:
            fighter.actor.angle = self.heading_to(fighter, goal)
            fighter.actor.pitch = 0
            if self.planar(fighter, self.feet(fighter), goal) > 12:
                move.z = 1
        if visible and self.clock >= fighter.fire_at:
            self.fire_bot(fighter)
        old = glm.vec3(fighter.actor.pos)
        self.move_actor(fighter, dt, move)
        self.track_stuck(fighter, dt, glm.length(move) > 0.1 and glm.length(fighter.actor.pos - old) < dt * 15,
                         flyer=False)
        self.after_move(fighter, dt)

    # -- flying bots (FCTF) ---------------------------------------------------

    def flight_goal(self, fighter, visible, target, supply=None):
        """Where a flyer wants its feet, and its mode. *supply* is the next
        point of its route to a pickup it needs (BotSupplies.goal), if any."""
        decision = fighter.decision
        choice = decision.goal if decision is not None else None
        task = self.game.task(fighter)
        role = task[0] if task is not None else None
        if supply is not None and role != "carry" and choice in ("retreat", "resupply"):
            # Health, armour or ammo it wants, by the flight graph.
            fighter.mode = "resupply"
            return supply
        # A carrier flies home and an attacker for the enemy flag whatever
        # they see: both shoot what they see on the way (update_flyer aims
        # at a visible enemy whatever the route) rather than stopping to
        # hover over it, which in open sky only made a target of them.
        committed = role in ("carry", "attack")
        if task is not None and (committed or not visible
                                 or choice in (None, "objective", "chase", "roam", "investigate", "resupply")):
            role, pos = task
            fighter.mode = {"carry": "flag carrier", "chase": "chasing carrier", "escort": "escort",
                            "defend": "defend", "attack": "attack flag"}[role]
            return (pos[0], pos[1] + 8, pos[2])
        if visible:
            fighter.mode = "fight"
            p = self.feet(target)
            return (p[0], p[1] + 96, p[2])
        if fighter.last_seen is not None:
            fighter.mode = "search"
            return fighter.last_seen
        fighter.mode = "roam"
        if not fighter.route and len(self.flight):
            i = self.rng.randrange(len(self.flight))
            return tuple(self.flight.pos[i].tolist())
        return fighter.route[-1] if fighter.route else None

    def update_flyer(self, fighter, dt):
        """Fly in 3D: an A* route over the flight graph, steered with Fio's
        zero-g Player physics, aiming and firing at what it sees."""
        import glm
        target = self.fighters.get(fighter.target)
        visible = (fighter.visible and target is not None and target.alive
                   and self.visible_points(self.eye(fighter), self.eye(target)))
        here = self.feet(fighter)
        supply = fighter.supplies.goal(visible) if self.flight is not None else None
        goal = self.flight_goal(fighter, visible, target, supply)
        if fighter.mode == "resupply":
            # BotSupplies planned this route by the flight graph and keeps it.
            waypoint = supply
            last = len(fighter.supplies.route) <= 1
        else:
            if goal is not None and (self.clock >= fighter.route_at or not fighter.route):
                fighter.route = self.flight.route(here, goal) if self.flight is not None else [goal]
                fighter.route_at = self.clock + 0.75
                fighter.navigation_reason = "" if fighter.route else "No flight route"
            if fighter.route:
                self.flight.advance(fighter.route, here)
            waypoint = fighter.route[0] if fighter.route else goal
            last = len(fighter.route) <= 1
        if self.clock < fighter.escape_until and fighter.sidestep:
            way = fighter.sidestep["way"]
            waypoint = (here[0] + way[0] * 96, here[1] + way[1] * 96, here[2] + way[2] * 96)
            last = True
        from .flight import thrust_heading, wanted_velocity
        if visible:
            offset = glm.vec3(self.aim_point(fighter, target)) - glm.vec3(self.eye(fighter))
            aim = (math.atan2(offset.x, offset.z) + fighter.aim_error[0],
                   math.atan2(offset.y, math.hypot(offset.x, offset.z)) + fighter.aim_error[1])
        elif waypoint is not None:
            aim = (math.atan2(waypoint[0] - here[0], waypoint[2] - here[2]), 0.0)
        else:
            aim = (fighter.actor.angle, 0.0)
        heading = None
        if waypoint is not None:
            v = fighter.actor.velocity
            # Through the route's points at speed; slowing only for the last.
            heading = thrust_heading((v.x, v.y, v.z), wanted_velocity(here, waypoint, stop=last))
        old = glm.vec3(fighter.actor.pos)
        if heading is not None:
            fighter.actor.angle, fighter.actor.pitch = heading[0], heading[1]
            self.move_actor(fighter, dt, glm.vec3(0, 0, 1), zero_g=True)
        else:
            self.move_actor(fighter, dt, glm.vec3(0), zero_g=True)
        fighter.actor.angle, fighter.actor.pitch = aim
        if visible and self.clock >= fighter.fire_at:
            self.fire_bot(fighter)
        moved = glm.length(fighter.actor.pos - old)
        wanted = heading is not None and waypoint is not None and math.dist(here, waypoint) > 48
        self.track_stuck(fighter, dt, wanted and moved < dt * 20 and glm.length(fighter.actor.velocity) < 40,
                         flyer=True)
        self.after_move(fighter, dt)

    def fall(self, fighter, dt):
        """A dead flyer has no lift: its body falls (along a volume's
        gravity in one) until it lands or respawns."""
        import glm
        if fighter.entity is None or fighter.actor.on_ground:
            return
        self.move_actor(fighter, dt, glm.vec3(0))
        self.sync_entity_position(fighter)

    def fire_bot(self, shooter, selected=None, cadence=None):
        import glm
        if not shooter.alive or self.finished:
            return
        target = self.fighters.get(shooter.target)
        target_distance = distance(self.feet(shooter), self.feet(target)) if target else 400
        if selected is not None and selected in shooter.supplies.weapons:
            item = self.logic.combat_runtime.items.resolve(selected)
            weapon = item.weapon if item is not None else None
            if weapon is not None and shooter.supplies.ammo < weapon.ammo_per_shot:
                return
        else:
            weapon = shooter.supplies.weapon(target_distance) if shooter.supplies is not None else None
        if weapon is None:
            return
        shooter.supplies.ammo -= weapon.ammo_per_shot
        if cadence is None:
            # Fuzzy aggression quickens or slows the skill's cadence (0.5,
            # the undecided value, keeps it exactly).
            cadence = self.skill(shooter)[2] * (1.15 - 0.3 * self.aggression(shooter))
        shooter.fire_at = self.clock + max(weapon.cooldown, cadence)
        shooter.shoot_until = self.clock + 0.12
        shooter.protected_until = 0
        self.noises.append((self.clock, self.feet(shooter), shooter.key))
        origin = glm.vec3(self.eye(shooter))
        yaw, pitch = shooter.actor.angle, shooter.actor.pitch
        direction = glm.vec3(math.sin(yaw) * math.cos(pitch), math.sin(pitch),
                             math.cos(yaw) * math.cos(pitch))
        combat = self.logic.combat_runtime
        self.logic.game_state.queue_sound({"file": weapon.sound, "volume": 0.6,
                                            "position": tuple(origin), "radius": 1200})
        if weapon.mode == "projectile":
            speed = weapon.projectile_speed
            combat._add_monster_projectile(tuple(origin), tuple(direction * speed), id(shooter.entity),
                                           weapon.damage, min(weapon.range, 2048) / speed)
            return
        for pellet in range(weapon.pellets):
            ray = combat._scatter(direction, weapon.spread, pellet)
            self.fire_ray(shooter, weapon, origin, ray)

    def fire_ray(self, shooter, weapon, origin, direction):
        import glm
        combat = self.logic.combat_runtime
        reach = weapon.range
        wall, _ = combat._trace_brushes(self.logic.collision_runtime.collision_rows(), origin, direction, reach)
        victim, nearest = None, min(wall, reach)
        for other in self.fighters.values():
            if other is shooter or not other.alive:
                continue
            center = glm.vec3(other.actor.pos)
            half = glm.vec3(other.actor.width / 2, other.actor.height / 2, other.actor.depth / 2)
            hit, dist = combat.intersect_ray_aabb(origin, direction, center - half, center + half, reach)
            if hit and dist < nearest:
                victim, nearest = other, dist
        if victim is None:
            return
        damage = weapon.damage
        if victim.entity is not None:
            self.logic.monster_ai._apply_monster_damage(victim.entity, damage, attacker=shooter.entity)
        else:
            self._human_attacker = shooter
            self.logic.player_runtime.damage_source = tuple(shooter.actor.pos)
            try:
                self.logic.trigger_runtime._apply_player_damage(damage)
            finally:
                self._human_attacker = None

    def step(self, delta):
        dt = max(0.0, min(float(delta), 0.1))
        keys = self.logic.game_state.get_keys()
        restart_key = 0x52 in keys  # R, only after the match ends.
        if self.restart_requested or (self.finished and restart_key and not self._restart_key):
            self.restart()
        self._restart_key = restart_key
        if not self.finished:
            self.clock += dt
            if self.duration and self.clock >= self.duration:
                self.finish("Time limit")
        if not self.finished:
            due = [f for f in self.fighters.values() if f.entity is not None and f.role == "bot"
                   and f.alive and not f.spectator and self.clock >= f.think_at]
            if len(due) >= fuzzy.FUZZY_VECTOR_FROM:
                # Many bots think this tick: perceive each, then one batch.
                for fighter in due:
                    self.think(fighter)
                self.decide(due)
            for fighter in self.fighters.values():
                if fighter.spectator:
                    if fighter.role == 'remote' and self.network is not None:
                        self.network.update_remote(fighter, dt)
                    continue
                if not fighter.alive:
                    if self.clock >= fighter.respawn_at:
                        self.respawn(fighter)
                    elif fighter.fly:
                        self.fall(fighter, dt)
                elif fighter.entity is not None:
                    if fighter.entity.properties.get("dead") or fighter.entity.properties.get("health", 1) <= 0:
                        self.kill(fighter)
                    else:
                        if fighter.role == "remote" and self.network is not None:
                            self.network.update_remote(fighter, dt)
                        else:
                            self.update_bot(fighter, dt)
                elif self.logic.player_runtime.player_health <= 0 or self.logic.player_runtime.player_dead:
                    self.kill(fighter)
                if self.finished:
                    break
            if not self.finished:
                self.game.step()
        for fighter in self.fighters.values():
            if fighter.spectator:
                self.spectators.follow(fighter)
        self.noises = [n for n in self.noises if self.clock - n[0] < 2]
        if self._heard_cache:
            # A sound is tested once per listener while it lasts; forget
            # the answers with the sounds.
            import time
            now = time.perf_counter()
            self._heard_cache = {key: value for key, value in self._heard_cache.items()
                                 if ((self.clock - key[0][1] < 2) if key[0][0] == "n"
                                     else (now - key[0][1] < 3))}
        self.feed = [entry for entry in self.feed if self.clock < entry[0]][-4:]
        self.publish()

    def describe(self, fighter):
        """Lines for the `pick` panel: what the bot stored at its last
        decision (nothing is evaluated here)."""
        def fmt(v):
            return "-" if v is None else f"({v[0]:.0f}, {v[1]:.0f}, {v[2]:.0f})" if isinstance(v, (tuple, list)) else str(v)
        props = fighter.entity.properties
        supplies = fighter.supplies
        lines = [f"{fighter.name}   team {fighter.team or '-'}   skill {props.get('skill', 'normal')}"
                 f"   {'flying' if fighter.fly else 'walking'} ({self.mass(fighter):.0f} kg)",
                 f"Health {self.health(fighter)}   Armour {supplies.armor if supplies else 0}"
                 f"   {'alive' if fighter.alive else 'dead'}   mode {fighter.mode}"]
        if supplies is not None:
            registry = self.logic.combat_runtime.items
            ammo = []
            for name in sorted(supplies.weapons):
                item = registry.resolve(name)
                per = item.weapon.ammo_per_shot if item is not None and item.weapon is not None else 0
                ammo.append(f"{name}: {'inf' if per == 0 else supplies.ammo}")
            lines.append(f"Weapon {supplies.active}   Ammo {', '.join(ammo)}")
            target = supplies.target
            lines.append("Desired item: " + (f"{target.properties.get('name', 'pickup')} "
                                              f"({target.properties.get('collect_type', '?')})" if target is not None else "-"))
        enemy = self.fighters.get(fighter.target)
        lines.append(f"Target enemy: {enemy.name if enemy else '-'}   visible {fighter.visible}"
                     f"   last seen {fmt(fighter.last_seen)}")
        route = fighter.route
        lines.append(f"Route goal {fmt(tuple(route[-1]) if route else None)}   next "
                     f"{getattr(route[0], 'name', '') if route else ''} {fmt(tuple(route[0]) if route else None)}"
                     f"   {fighter.navigation_reason}")
        heard = fighter.heard
        lines.append("Heard: " + (f"{heard['kind']} at {fmt(heard['pos'])}, {self.clock - heard['at']:.1f}s ago"
                                  if heard else "nothing"))
        step = fighter.sidestep
        lines.append(f"Stuck {fighter.stuck:.2f}s   " + (
            f"sidestep side {step['side']} (#{step['count']}), {max(0, fighter.escape_until - self.clock):.2f}s left"
            if step else "no sidestep"))
        decision = fighter.decision
        if decision is None:
            lines.append("Fuzzy: no decision yet")
            return lines
        task = fighter.task
        lines.append(f"Chosen goal: {decision.goal}   aggression {decision.aggression:.2f}"
                     + (f"   task {task[0]} {fmt(task[1])}" if task else ""))
        desires = [f"{name} {value:.2f}" for name, value in zip(fuzzy.DESIRES, decision.desires)]
        lines.append("Desires: " + "  ".join(desires[:4]))
        lines.append("         " + "  ".join(desires[4:]))
        lines.append("Inputs:")
        for name, crisp, degrees in decision.describe_inputs():
            terms = ", ".join(f"{t} {d:.2f}" for t, d in degrees.items())
            value = "far" if crisp >= fuzzy.FAR else f"{crisp:.2f}"
            lines.append(f"  {name} = {value}" + (f"  [{terms}]" if terms else ""))
        lines.append("Fired rules:")
        for text, strength in decision.fired()[:10]:
            lines.append(f"  {strength:.2f}  {text}")
        return lines

    def publish(self):
        from engine.monster_facing import face_direction
        from engine.monster_ai import _set_render_flag
        # Stock MonsterAI deliberately skips these actors. Publish their real
        # aim heading for local bots, host-side guests and replicated players.
        for fighter in self.fighters.values():
            if fighter.entity is not None:
                yaw = fighter.actor.angle
                face_direction(fighter.entity, (math.sin(yaw), 0, math.cos(yaw)))
                _set_render_flag(fighter.entity, 'is_shooting',
                                 fighter.alive and self.clock < fighter.shoot_until)
        rows = sorted(self.fighters.values(), key=lambda f: (-f.frags, f.deaths, f.name))
        human = self.fighters["player"]
        leaders = self.leaders()
        # Immutable replacement: render thread never traverses live AI state.
        self.snapshot = dict(
            rows=tuple((f.name, f.frags, f.deaths, f.alive) for f in rows),
            remaining=max(0, math.ceil(self.duration - self.clock)) if self.duration else None,
            limit=self.limit, finished=self.finished,
            winner=self.result_winner if self.finished else "Draw" if len(leaders) != 1 else leaders[0].name,
            reason=self.reason, feed=tuple(text for _, text in self.feed),
            respawn=max(0, math.ceil(human.respawn_at - self.clock)) if not human.alive else 0,
            show=bool(self.settings.properties.get("show_hud", True)),
            mode=self.game.mode, team_scores=tuple(self.game.scores.items()),
            capture_limit=self.game.capture_limit,
            teams=tuple((f.name, f.team, f.captures, f.carrying) for f in rows),
            flags=tuple((flag.team, "carried" if flag.carrier else "dropped" if flag.dropped else "home")
                        for flag in self.game.flags.values()) if self.game.ctf else (),
            network_client=self.network is not None and self.network.is_client,
            spectating=human.spectator,
            watching=self.fighters[human.spectator_target].name if human.spectator_target in self.fighters else None,
            spectators=tuple(f.name for f in rows if f.spectator),
            watchable=tuple((f.key, f.name, f.team, f.alive, f.spectator) for f in rows),
        )

    def stop(self):
        if not self._started:
            return
        self._started = False
        meet = getattr(self.logic.monster_ai, "physics", None)
        if meet is not None and hasattr(meet, "unregister_actors"):
            meet.unregister_actors(self)
        self._pushed_bodies = {}
        self.spectators.stop()
        if self.network is not None:
            self.network.close()
            self.network = None
        self.game.stop()
        for obj, name, original, wrapped in reversed(self._hooks):
            if getattr(obj, name) is wrapped:
                setattr(obj, name, original)
        self._hooks.clear()
        for entity, pos, properties in self._authored:
            entity.pos = list(pos)
            entity.properties.clear()
            entity.properties.update(copy.deepcopy(properties))
        scene = self.logic.editor_state.things
        for entity in self._spawned:
            if entity in scene:
                scene.remove(entity)
        for entity, index in reversed(self._removed):
            if entity not in scene:
                scene.insert(index, entity)
        if (self._spawned or self._removed) and self.logic.session_runtime.play_mode:
            self.logic.world_runtime.build_entity_caches()
        rt = self.logic.player_runtime
        for key, value in self._player_state.items():
            setattr(rt, key, value)
        combat = self.logic.combat_runtime
        combat.weapons, combat.active_weapon, combat.player_ammo = self._loadout
        if rt.player is not None:
            import glm
            pos, angle, pitch = self._player_pose
            rt.player.pos, rt.player.angle, rt.player.pitch = glm.vec3(pos), angle, pitch
            rt.player.velocity = glm.vec3(0)
        self.snapshot = {}
