"""Everything that a playable figure needs, from its poses."""

import json

from common import *  # noqa: F403


class Figure:
    """Poses are functions of angle and frame that give `Cells`. Subclasses say the rest."""

    # How much higher gear sits on the figure than on the adventurer, in rows of the figure.
    helmet_up = armour_up = shield_up = 0
    # Frames in which it still stands while it falls.
    upright = [2, 3, 4]
    # Of the poses on foot. The game takes the frame of the part with the largest area for all of
    # them, so whoever is higher than gear must be as wide: 9 for a sword or shield.
    stand_width = None
    # Of the poses on skis and in a swing on skis: 11 for arms that need more room.
    ski_widths = (None, None)
    more_adjustments = ()

    @staticmethod
    def skis(angle, state):
        return ski.ski_cells(angle, state)

    @staticmethod
    def poles(angle, state):
        return ski.pole_cells(angle, state)

    def poles_in_swing(self, angle, state):
        return self.poles(angle, state)

    def strike_on_skis(self, angle, frame, grips):
        return self.strike(angle, frame, grips, is_locked=True)

    def adjustments(self, gear):
        """What the profile says about gear, which was drawn for the adventurer."""
        result = []
        families = [["stand", "ski"], ["attack", "ski-attack"], ["wolf-rider"],
                    ["wolf-attack-rider"], ["bee-rider"], ["death"]]
        everywhere = sum(families[:-1], [])
        for item, up in (("normal_helmet", self.helmet_up), ("normal_armour", self.armour_up)):
            up += LIFT
            if up:
                result.append({"item": item, "families": everywhere, "offset": [0, up]})
                result.append({"item": item, "families": ["death"], "frames": self.upright,
                               "offset": [0, up]})
        result += self.more_adjustments
        # Who lies on the ground lies on everything that they wore.
        lying = [frame for frame in range(5) if frame not in self.upright]
        for item in ("normal_helmet", "normal_armour", "normal_sword", "shield_item",
                     "weapon_crossbow"):
            result.append({"item": item, "families": ["death"], "frames": lying,
                           "is_behind": True})
        for names in families:
            is_death = names == ["death"]
            result += self.swords(gear, names, is_death) + self.shields(gear, names, is_death)
        return result

    def swords(self, gear, names, is_death):
        result = []
        steps, _ = gear.sword(names[0], self.hand)
        if is_death:
            steps = {key: step for key, step in steps.items() if key[1] in self.upright}
        count = max(frame for _, frame in gear.frames(names[0], "sword")) + 1
        for angle in range(ANGLES):
            by_step = {}
            for (of, frame), step in steps.items():
                if of == angle and step:
                    by_step.setdefault(step, []).append(frame)
            for step, frames in by_step.items():
                entry = {"item": "normal_sword", "families": names, "angles": [angle]}
                if len(frames) < count:
                    entry["frames"] = frames
                result.append(entry | {"offset": [step, 0]})
        return result

    def shields(self, gear, names, is_death):
        shields, by_step = gear.frames(names[0], "shield"), {}
        for angle in range(ANGLES):
            columns = [x for (of, frame), places in shields.items()
                       if of == angle and (frame in self.upright or not is_death) for x, _ in places]
            middle = sum(columns) / len(columns) if columns else 0
            is_beside = angle not in SIDES and abs(middle) >= 0.5 and self.hand(angle, True) > 2
            by_step.setdefault((1 if middle > 0 else -1) if is_beside else 0, []).append(angle)
        result = []
        up = self.shield_up + LIFT
        for step, angles in by_step.items():
            if step or up:
                entry = {"item": "shield_item", "families": names, "angles": angles}
                if is_death:
                    entry["frames"] = self.upright
                result.append(entry | {"offset": [step, up]})
        return result

    def profile_file(self, gear):
        name = self.alias
        head = {
            "skin": self.skin, "profile": self.profile, "slug": f"{name}_player", "alias": name,
            "kinds": ["idle_walk", "attack", "death", "ski", "ski_attack"],
            "bodies": {"stand": f"{name}-body", "death": f"{name}-plydie", "ski": f"ski-{name}",
                       "ski-attack": f"ski-attack-{name}"},
        }
        lines = ["{"] + [f"    {json.dumps(k)}: {json.dumps(v)}," for k, v in head.items()]
        fit = ",\n".join(f"            {json.dumps(e)}" for e in self.adjustments(gear))
        lines += ['    "gear": {', '        "adjust": [', fit, "        ]", "    }", "}", ""]
        return "\n".join(lines).encode()

    def build(self, sprites):
        """The sheets with the owners of their cells, and all files by name."""
        gear = Gear(sprites)
        grips = {name: gear.sword(name, self.hand)[1] for name in ("attack", "wolf-attack-rider")}

        def of(family, frames, draw, width=None):
            model, crown = gear.canvas(family)
            # A helmet begins one row above the head of the adventurer.
            return sheet(model, frames, crown, draw, width, 1 + self.helmet_up)

        def with_skis(anims, drawn, poles_at):
            def skis(angle, state):
                cells = self.skis(angle, state).items()
                return {(x, half - 2 * LIFT): colour for (x, half), colour in cells}

            def poles(angle, state):
                cells = poles_at(angle, state).items()
                return {(x, y - LIFT): pole for (x, y), pole in cells}

            return on_skis(drawn, anims, ski.gear(anims, skis, poles))

        def strike(angle, frame, _):
            return self.strike(angle, frame, grips["attack"])

        def strike_on_skis(angle, frame, _):
            return self.strike_on_skis(angle, frame, grips["attack"])

        def strike_on_wolf(angle, frame, _):
            cells = self.strike(angle, frame, grips["wolf-attack-rider"], is_locked=True)
            return on_wolf(cells, angle)

        name, own = self.alias, f"skins/{self.alias}"
        sheets = {
            f"{name}-body": of("stand", 9, lambda a, f, _: self.walk(a, f), self.stand_width),
            f"{name}-plydie": of("death", 5, lambda a, f, _: self.fall(a, f)),
            f"ski-{name}": with_skis(
                (1, 8), of("stand", 9, lambda a, f, _: self.ski(a, f), self.ski_widths[0]),
                self.poles),
            f"ski-attack-{name}": with_skis(
                (8,), of("attack", 8, strike_on_skis, self.ski_widths[1]),
                self.poles_in_swing),
            f"{own}/attack": of("attack", 8, strike),
            f"{own}/wolf-rider": of("wolf-rider", 9,
                                    lambda a, f, _: on_wolf(self.ride(a, False), a)),
            f"{own}/wolf-attack-rider": of("wolf-attack-rider", 8, strike_on_wolf),
            f"{own}/bee-rider": of("bee-rider", 3,
                                   lambda a, f, r: on_bee(self.ride(a, True), a, r)),
        }
        files = {f"{sheet}.xp": ski.written(layers) for sheet, (layers, _) in sheets.items()}
        return sheets, files | {f"{own}/profile.json": self.profile_file(gear)}


def on_wolf(cells, angle):
    """The head of the wolf is in front of the rider."""
    if angle in (S, SE, SW):
        hidden = {S: range(-1, 3), SE: range(1, 5), SW: range(-4, 0)}[angle]
        for x, y in list(cells):
            if x in hidden and y >= 4 + LIFT:
                del cells[x, y]
    return cells


def on_bee(cells, angle, is_reflection):
    # From below, the bee hides the wheels.
    if is_reflection and angle not in SIDES:
        for x, y in list(cells):
            if y >= 7 + LIFT:
                del cells[x, y]
    return cells
