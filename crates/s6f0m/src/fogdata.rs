//! Built-in Fog libraries embedded in the compiler.

pub struct BuiltinFog {
    pub name: &'static str,
    pub description: &'static str,
    pub source: &'static str,
    pub crafts: usize,
}

pub const BUILTIN_FOGS: &[BuiltinFog] = &[
    BuiltinFog {
        name: "Halo",
        description: "Paint a moving rainbow into a NeoPixel strip buffer.",
        source: include_str!("../../../fogs/Halo.fog"),
        crafts: 1,
    },
    BuiltinFog {
        name: "Beacon",
        description: "Small helper around blink; an example Fog for new users.",
        source: include_str!("../../../fogs/Beacon.fog"),
        crafts: 1,
    },
    BuiltinFog {
        name: "Npxlm",
        description: "NPXLM converted to S6F0M: named colours and hue rainbows for the onboard NeoPixel and PWM RGB LED.",
        source: include_str!("../../../fogs/Npxlm.fog"),
        crafts: 12,
    },
    BuiltinFog {
        name: "Thermo",
        description: "MCP9808-style I2C temperature sensor helper written in S6F0M (converted from Arduino C++).",
        source: include_str!("../../../fogs/Thermo.fog"),
        crafts: 2,
    },
    BuiltinFog {
        name: "Servo",
        description: "Hobby servo helper library in pure S6F0M: 50 Hz PWM (500..2400 us), center, steer, sweep, and detach.",
        source: include_str!("../../../fogs/Servo.fog"),
        crafts: 5,
    },
];

pub fn builtin_fog(name: &str) -> Option<&'static BuiltinFog> {
    BUILTIN_FOGS.iter().find(|f| f.name.eq_ignore_ascii_case(name))
}

pub fn builtin_fog_craft_count() -> usize {
    BUILTIN_FOGS.iter().map(|f| f.crafts).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_source;

    #[test]
    fn embedded_fogs_parse_and_craft_counts_match() {
        for fog in BUILTIN_FOGS {
            let program = parse_source(fog.source).expect("built-in Fog must parse");
            let mut count = 0;
            for item in &program.items {
                if let crate::ast::Item::Fog { items, .. } = item {
                    count += items
                        .iter()
                        .filter(|i| matches!(i, crate::ast::Item::Craft { .. }))
                        .count();
                }
            }
            assert_eq!(count, fog.crafts, "{}", fog.name);
        }
    }
}
