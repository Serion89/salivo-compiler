# `@salivo/ecs`

High-performance Entity Component System (ECS) game engine foundation for **Salivo**.

```salivo
module main;

><salivo_ecs::{create_world, spawn_entity};

func main() -> int {
    let world = create_world();
    let player = spawn_entity(world);
    outln("Spawned Entity in ECS World!");
    return 0;
}
```
