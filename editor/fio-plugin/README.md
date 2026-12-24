# fio-plugin

A home for plugins written in Rust: a plugin registers entity types, menu items, console commands and generators, and can
be switched off. No other crate uses it at present; the program's Plugins menu has its own module in `app/fio-app`.

## Modules in `src/`

- `generator.rs`: entities that make brushes and other entities from their settings, and make them again on a change.
- `lib.rs`: what a plugin can register, and the manager that loads plugins.
- `shipped.rs`: the Tidy and Deathmatch plugins.
