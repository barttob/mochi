//! Spread in words, for screen readers: the windows as in Flip, then the virtual desktops.

use mochi_flip::aloud as flip;
use mochi_ui::aloud::{Act, Node, Role, Scene, Spot as Place, id_of};

use crate::logic::{Effect, Spot, State};
use crate::view::Look;

fn spot_id(spot: Spot) -> u64 {
    match spot {
        Spot::Desktop(index) => id_of(("desktop", index)),
        Spot::New => id_of("new desktop"),
    }
}

pub fn scene(state: &State, look: &Look, scale: f32) -> Scene {
    let mut scene = Scene::window("All windows");
    let place = Place { scale, ..Place::default() };
    flip::windows(&mut scene, &state.flip, &look.tiles, &place);
    let parent =
        scene.push(Node { id: id_of("desktops"), role: Role::List, name: "Desktops".into(), ..Node::default() });
    for hit in &look.spots {
        let (role, name, chosen) = match hit.spot {
            Spot::Desktop(index) => {
                let Some(desktop) = state.desktops.list.get(index) else { continue };
                (Role::Item, desktop.name.clone(), Some(index == state.desktops.current))
            }
            Spot::New => (Role::Button, "New desktop".into(), None),
        };
        let (id, rect) = (spot_id(hit.spot), place.pixels(hit.rect));
        scene.push(Node { id, parent, role, name, rect, chosen, acts: true, ..Node::default() });
    }
    scene.enclose(parent);
    scene
}

/// Does what a reader wants with a window, the filter or a desktop.
pub fn act(state: &mut State, look: &Look, id: u64, act: &Act) -> Effect {
    match look.spots.iter().find(|hit| spot_id(hit.spot) == id) {
        Some(hit) if *act == Act::Do => state.click_spot(hit.spot),
        Some(_) => Effect::None,
        None => {
            let effect = flip::act(&mut state.flip, id, act);
            state.effect(effect)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logic::SpotHit;
    use mochi_core::command::{Action, Invocation};
    use mochi_ui::RectF;

    #[test]
    fn desktops_come_after_the_windows_and_can_be_gone_to() {
        let mut state = State::default();
        state.take(crate::logic::tests::news(&[(1, "Mail", 0), (2, "Notes", 1)], 2), true);
        let hit = |spot| SpotHit { rect: RectF::new(0.0, 0.0, 10.0, 10.0), spot };
        let spots = vec![hit(Spot::Desktop(0)), hit(Spot::Desktop(1)), hit(Spot::New)];
        let look = Look { spots, ..Look::default() };
        let scene = scene(&state, &look, 1.0);
        let chosen: Vec<_> = scene.nodes.iter().filter(|n| n.chosen == Some(true)).map(|n| n.name.clone()).collect();
        assert_eq!(chosen, ["Mail".to_string(), state.desktops.list[state.desktops.current].name.clone()]);
        assert_eq!(scene.nodes.last().unwrap().name, "New desktop");
        let other = 1 - state.desktops.current;
        let go = Action::Command(Invocation::with_arg("desktops.switch", (other + 1).to_string()));
        assert_eq!(act(&mut state, &look, spot_id(Spot::Desktop(other)), &Act::Do), Effect::Leave(go));
        let window = scene.nodes.iter().find(|node| node.name == "Notes").unwrap().id;
        assert_eq!(act(&mut state, &look, window, &Act::Do), Effect::Switch(2));
    }
}
