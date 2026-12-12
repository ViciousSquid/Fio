"""A monster's Non-hostile flag and Projectile Sprite do what the editor says.

* Non-hostile: it never chases or attacks the player, as every monster under
  ``notarget`` -- on the per-monster path and when enough monsters are awake
  for the dense pass.
* Projectile Sprite: a flying monster's shots are published with its own
  sprite (``projectile_sprite_batches``); the rest stay in the default batch.
"""

import numpy as np
import pytest

from engine.monster_constants import MONSTER_SHOOT_INTERVAL

pytestmark = pytest.mark.qt

TICK = 1.0 / 30.0


@pytest.mark.parametrize("count", [1, 6], ids=["per-monster", "dense"])
def test_a_non_hostile_monster_neither_chases_nor_shoots(
        monster_factory, ai_world, flat_ground, count):
    monsters = [monster_factory("calm_%d" % i, (500, 96, 120 * i), non_hostile=True)
                for i in range(count)]
    ai, logic = ai_world(brushes=flat_ground, things=monsters)
    start = [m.pos[0] for m in monsters]
    for _ in range(int(MONSTER_SHOOT_INTERVAL / TICK) + 4):
        ai.update(TICK)
    for monster, x in zip(monsters, start):
        assert monster.pos[0] == pytest.approx(x), (
            "non-hostile '%s' walked at the player: x %.1f -> %.1f"
            % (monster.name, x, monster.pos[0]))
    assert logic.damage_applied == [], "a non-hostile monster hit the player"


def test_a_hostile_monster_beside_it_still_attacks(monster_factory, ai_world,
                                                   flat_ground):
    calm = monster_factory("calm", (500, 96, 300), non_hostile=True)
    angry = monster_factory("angry", (500, 96, 0), damage=13)
    ai, logic = ai_world(brushes=flat_ground, things=[calm, angry])
    for _ in range(int(MONSTER_SHOOT_INTERVAL / TICK) + 2):
        ai.update(TICK)
    assert logic.damage_applied == [13]
    assert calm.pos[0] == pytest.approx(500.0)


def test_projectiles_are_published_with_their_monster_s_sprite(ai_world):
    _ai, logic = ai_world()
    combat = logic.combat_runtime
    combat.note_projectile_sprite(11, 'assets/sprites/monsters/fireball.png')
    combat.note_projectile_sprite(12, '')                 # the default
    combat.note_projectile_sprite(13, 'assets/sprites/monsters/fireball.png')
    for owner, x in ((11, 1.0), (12, 2.0), (13, 3.0), (12, 4.0)):
        combat._add_monster_projectile((x, 0.0, 0.0), (0.0, 0.0, 1.0), owner, 5, 5.0)

    plain = combat._publish_projectile_render_snapshot()

    assert sorted(plain[:, 0].tolist()) == [2.0, 4.0]
    assert len(combat.projectile_sprite_batches) == 1
    sprite, positions = combat.projectile_sprite_batches[0]
    assert sprite == 'assets/sprites/monsters/fireball.png'
    assert sorted(positions[:, 0].tolist()) == [1.0, 3.0]
    assert positions.dtype == np.float32

    combat.clear_projectiles()
    assert combat.projectile_sprite_batches == ()


def test_without_projectile_sprites_one_default_batch_is_published(ai_world):
    _ai, logic = ai_world()
    combat = logic.combat_runtime
    combat._add_monster_projectile((1.0, 0.0, 0.0), (0.0, 0.0, 1.0), 5, 5, 5.0)
    plain = combat._publish_projectile_render_snapshot()
    assert plain.shape == (1, 3)
    assert combat.projectile_sprite_batches == ()


def test_a_flying_monster_s_shot_carries_its_sprite(monster_factory, ai_world):
    import glm
    flyer = monster_factory("flyer", (0, 200, 0), monster_type='flying',
                            projectile_sprite='assets/sprites/monsters/fireball.png')
    ai, logic = ai_world(things=[flyer])
    ai._spawn_monster_projectile(flyer, glm.vec3(300, 200, 0), 5, id(flyer))
    logic.combat_runtime._publish_projectile_render_snapshot()
    (sprite, positions), = logic.combat_runtime.projectile_sprite_batches
    assert sprite == 'assets/sprites/monsters/fireball.png'
    assert len(positions) == 1
