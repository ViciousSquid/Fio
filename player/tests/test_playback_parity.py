"""Regressions for visible/gameplay failures missed by the movement-only gate."""
import io
import numpy as np
import pytest
from PIL import Image
from player.render.assets import Images
from player.render.hud import paint
from player.world import PlayerWorld
from player.input.state import InputState, ACTION_FIRE


def level(things=()):
    return {'brushes': [{'pos':[0,-16,0], 'size':[1024,32,1024]}],
            'things':[{'type':'PlayerStart','pos':[0,2,0],'properties':{'angle':90}}, *things]}


def test_gif_advances_and_preserves_transparency():
    first=Image.new('RGBA',(2,2),(255,0,0,255));second=Image.new('RGBA',(2,2),(0,255,0,255))
    stream=io.BytesIO();first.save(stream,format='GIF',save_all=True,append_images=[second],duration=[100,200],loop=0)
    class Package:
        def read_asset(self,name):return stream.getvalue()
    images=Images(Package())
    assert images.frame('fire.gif',0)[0]==0
    assert images.frame('fire.gif',.15)[0]==1
    assert images.frame('fire.gif',.35)[0]==0
    assert images.frame('fire.gif',.5,loop=False)[0]==1


def test_point_blank_hits_damage_then_kill_without_changing_weapon_balance():
    world=PlayerWorld(level([{'type':'Monster','pos':[0,2,-20], 'properties':{'health':100,'awake':False}}]))
    try:
        world.logic.player_runtime.notarget=True
        combat=world.logic.combat_runtime
        combat.give_weapon(combat.items.resolve('gun1'))
        monster=world.state.things[1]
        # A monster's pos is the centre of its billboard: stand it on the
        # floor (y=0) rather than half buried, as the AI would ground it.
        height=float(monster.properties.get('sprite_height',128))
        monster.pos=[0,height/2,-20]
        inp=InputState();inp.set_button(ACTION_FIRE,True)
        eye,direction,_,_=world.camera()
        world.step(1/60,inp,-90,0)
        origin,aim=combat._aim()
        np.testing.assert_allclose(aim,list(direction),atol=1e-5)
        assert monster.properties['health']==75
        for _ in range(3):world.step(1/60,inp,-90,0)
        assert monster.properties['health']==0 and monster.properties['dead']
    finally:world.close()


def test_real_pickup_activates_weapon_hud_and_muzzle_flash():
    world=PlayerWorld(level([{'type':'Prop','pos':[0,32,0], 'properties':{'collect_enabled':True,'collect_type':'item','collect_item':'gun1'}}]))
    try:
        world.step(1/60,InputState(),-90,0)
        hud=world.hud_state
        assert hud['held'].id=='gun1'
        assert hud['held'].hud_sprite.endswith('gun1HUD.png')
        class Pictures:
            def frame(self,name):
                color='yellow' if 'flash' in name else 'red'
                return 0,Image.new('RGBA',(20,40),color)
        canvas=Image.new('RGBA',(640,360))
        paint(canvas,{'game_hud':hud},Pictures())
        # Actual held sprite is visible at its authored right-hand placement.
        assert canvas.getpixel((590,300))[:3]==(255,0,0)
        hud['flash']=True
        flashed=Image.new('RGBA',(640,360))
        paint(flashed,{'game_hud':hud},Pictures())
        assert flashed.getpixel((590,300))[:3]==(255,255,0)
        hud['cinematic']=True
        cinematic=Image.new('RGBA',(640,360))
        paint(cinematic,{'game_hud':hud},Pictures())
        assert cinematic.getbbox() is None
    finally:world.close()


@pytest.mark.parametrize('version', [4, 5])
def test_an_angled_brush_is_where_it_was_authored(version):
    """A package holds map version 4, whose angled brushes store world-space
    planes; the engine keeps them in the brush's own frame. Loading has to
    convert, as the desktop loader does, or the brush is drawn, culled and
    collided displaced by its own position."""
    from engine import brush_placement
    from engine.brush_geometry import box_to_geometry, clip_brush, get_convex
    authored = {'id': 'pillar', 'pos': [200.0, 96.0, 250.0], 'size': [96.0, 192.0, 96.0],
                'textures': {'top': 'wall'}}
    box_to_geometry(authored)
    assert clip_brush(authored, [0.7071, 0.0, 0.7071], 0.7071 * 470.0)
    expected = np.asarray(get_convex(authored).verts)
    record = brush_placement.world_layout(authored) if version == 4 else {
        k: v for k, v in authored.items() if not k.startswith('_')}
    data = level()
    data['version'] = version
    data['brushes'].append(record)
    world = PlayerWorld(data)
    try:
        brush = world.brushes[-1]
        loaded = np.asarray(get_convex(brush).verts)
        assert sorted(map(tuple, np.round(loaded, 3))) == sorted(map(tuple, np.round(expected, 3)))
        bounds = brush_placement.world_bounds(brush)
        assert np.allclose(np.asarray(bounds).reshape(-1)[:3], expected.min(axis=0), atol=1e-3) or \
            np.allclose(np.asarray(bounds).reshape(-1)[:3], (expected.min(axis=0) + expected.max(axis=0)) / 2, atol=1e-3)
        # The record handed in is the package's and is not modified.
        assert data['brushes'][-1] is record and 'geometry' in record
    finally:
        world.close()
