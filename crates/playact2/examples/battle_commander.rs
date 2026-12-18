//! Game battle command use case: driving a turn-based combat AI with a behavior tree.
//!
//! Demonstrates:
//! - `#[derive(BTNode)]` strongly typed port nodes (`Input<T>` / `InOut<T>`) bound directly to blackboard keys;
//! - `ReactiveFallback` + `Sequence` forming the priority decision "survive -> burst -> empower -> basic attack -> defend";
//! - blackboard reads/writes and battle logging; the host's turn loop and enemy counterattack logic are decoupled from tree logic.
//!
//! Run: `cargo run -p playact2 --example battle_commander`

use playact2::*;

const LOG_KEY: &str = "battle_log";

fn append_log(ctx: &mut dyn NodeContext, line: impl Into<String>) -> Result<(), NodeError> {
    let mut entries = ctx
        .blackboard()
        .get(&Key::<Vec<String>>::new(LOG_KEY))?
        .unwrap_or_default();
    entries.push(line.into());
    ctx.blackboard_mut()
        .set(&Key::<Vec<String>>::new(LOG_KEY), entries)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Condition nodes
// ---------------------------------------------------------------------------

#[derive(BTNode)]
#[node(name = "PlayerLowHealth", kind = "condition")]
struct PlayerLowHealth {
    #[port(input)]
    player_hp: Input<i32>,
}

impl Node for PlayerLowHealth {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let hp = self.player_hp.get(ctx)?;
        Ok(if hp <= 35 {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[derive(BTNode)]
#[node(name = "HasPotion", kind = "condition")]
struct HasPotion {
    #[port(input)]
    potions: Input<i32>,
}

impl Node for HasPotion {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let potions = self.potions.get(ctx)?;
        Ok(if potions > 0 {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[derive(BTNode)]
#[node(name = "CanCastFireball", kind = "condition")]
struct CanCastFireball {
    #[port(input)]
    enemy_hp: Input<i32>,
    #[port(input)]
    player_mp: Input<i32>,
    #[port(input)]
    fireball_cost: Input<i32>,
}

impl Node for CanCastFireball {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let enemy_hp = self.enemy_hp.get(ctx)?;
        let mp = self.player_mp.get(ctx)?;
        let cost = self.fireball_cost.get(ctx)?;
        Ok(if enemy_hp > 0 && mp >= cost {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[derive(BTNode)]
#[node(name = "NeedsEmpower", kind = "condition")]
struct NeedsEmpower {
    #[port(input)]
    empowered: Input<bool>,
    #[port(input)]
    player_mp: Input<i32>,
    #[port(input)]
    empower_cost: Input<i32>,
}

impl Node for NeedsEmpower {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let empowered = self.empowered.get(ctx)?;
        let mp = self.player_mp.get(ctx)?;
        let cost = self.empower_cost.get(ctx)?;
        Ok(if !empowered && mp >= cost {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

#[derive(BTNode)]
#[node(name = "EnemyAlive", kind = "condition")]
struct EnemyAlive {
    #[port(input)]
    enemy_hp: Input<i32>,
}

impl Node for EnemyAlive {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let enemy_hp = self.enemy_hp.get(ctx)?;
        Ok(if enemy_hp > 0 {
            Status::Success
        } else {
            Status::Failure
        })
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Condition
    }
}

// ---------------------------------------------------------------------------
// Action nodes
// ---------------------------------------------------------------------------

#[derive(BTNode)]
#[node(name = "DrinkPotion", kind = "action")]
struct DrinkPotion {
    #[port(inout)]
    player_hp: InOut<i32>,
    #[port(inout)]
    potions: InOut<i32>,
    #[port(input)]
    potion_heal: Input<i32>,
}

impl Node for DrinkPotion {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let hp = self.player_hp.get(ctx)?;
        let heal = self.potion_heal.get(ctx)?;
        let potions = self.potions.get(ctx)?;
        let new_hp = (hp + heal).min(100);
        self.player_hp.set(ctx, new_hp)?;
        self.potions.set(ctx, potions - 1)?;
        append_log(ctx, format!("指挥官饮下治疗药水：生命 {hp} -> {new_hp}"))?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(BTNode)]
#[node(name = "CastFireball", kind = "action")]
struct CastFireball {
    #[port(inout)]
    player_mp: InOut<i32>,
    #[port(inout)]
    enemy_hp: InOut<i32>,
    #[port(input)]
    fireball_cost: Input<i32>,
    #[port(input)]
    fireball_damage: Input<i32>,
}

impl Node for CastFireball {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let mp = self.player_mp.get(ctx)?;
        let cost = self.fireball_cost.get(ctx)?;
        let damage = self.fireball_damage.get(ctx)?;
        let enemy_hp = self.enemy_hp.get(ctx)?;
        let new_enemy_hp = (enemy_hp - damage).max(0);
        self.player_mp.set(ctx, mp - cost)?;
        self.enemy_hp.set(ctx, new_enemy_hp)?;
        append_log(
            ctx,
            format!("施放火球术：造成 {damage} 伤害，敌人生命 {enemy_hp} -> {new_enemy_hp}"),
        )?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(BTNode)]
#[node(name = "Empower", kind = "action")]
struct Empower {
    #[port(inout)]
    player_mp: InOut<i32>,
    #[port(inout)]
    attack_power: InOut<i32>,
    #[port(inout)]
    empowered: InOut<bool>,
    #[port(input)]
    empower_cost: Input<i32>,
    #[port(input)]
    empower_bonus: Input<i32>,
}

impl Node for Empower {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let mp = self.player_mp.get(ctx)?;
        let cost = self.empower_cost.get(ctx)?;
        let attack = self.attack_power.get(ctx)?;
        let bonus = self.empower_bonus.get(ctx)?;
        let new_attack = attack + bonus;
        self.player_mp.set(ctx, mp - cost)?;
        self.attack_power.set(ctx, new_attack)?;
        self.empowered.set(ctx, true)?;
        append_log(
            ctx,
            format!("蓄力强化：攻击力 {attack} -> {new_attack}，消耗 {cost} 法力"),
        )?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(BTNode)]
#[node(name = "BasicAttack", kind = "action")]
struct BasicAttack {
    #[port(inout)]
    enemy_hp: InOut<i32>,
    #[port(input)]
    attack_power: Input<i32>,
}

impl Node for BasicAttack {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let enemy_hp = self.enemy_hp.get(ctx)?;
        let attack = self.attack_power.get(ctx)?;
        let new_enemy_hp = (enemy_hp - attack).max(0);
        self.enemy_hp.set(ctx, new_enemy_hp)?;
        append_log(
            ctx,
            format!("普通攻击：造成 {attack} 伤害，敌人生命 {enemy_hp} -> {new_enemy_hp}"),
        )?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

#[derive(BTNode)]
#[node(name = "Defend", kind = "action")]
struct Defend {
    #[port(inout)]
    player_hp: InOut<i32>,
    #[port(inout)]
    player_mp: InOut<i32>,
    #[port(inout)]
    shield: InOut<i32>,
    #[port(input)]
    shield_gain: Input<i32>,
    #[port(input)]
    defend_regen: Input<i32>,
    #[port(input)]
    defend_mp_gain: Input<i32>,
}

impl Node for Defend {
    fn tick(&mut self, ctx: &mut dyn NodeContext) -> Result<Status, NodeError> {
        let hp = self.player_hp.get(ctx)?;
        let mp = self.player_mp.get(ctx)?;
        let shield = self.shield_gain.get(ctx)?;
        let regen = self.defend_regen.get(ctx)?;
        let mp_gain = self.defend_mp_gain.get(ctx)?;
        let new_hp = (hp + regen).min(100);
        self.player_hp.set(ctx, new_hp)?;
        self.player_mp.set(ctx, mp + mp_gain)?;
        self.shield.set(ctx, shield)?;
        append_log(
            ctx,
            format!("举盾防御：获得 {shield} 护盾，恢复 {regen} 生命与 {mp_gain} 法力"),
        )?;
        Ok(Status::Success)
    }

    fn halt(&mut self, _ctx: &mut dyn NodeContext) -> Result<(), NodeError> {
        Ok(())
    }

    fn kind(&self) -> NodeKind {
        NodeKind::Action
    }
}

// ---------------------------------------------------------------------------
// Host turn loop (decoupled from behavior-tree logic)
// ---------------------------------------------------------------------------

fn log_len(tree: &Tree) -> usize {
    tree.blackboard()
        .get(&Key::<Vec<String>>::new(LOG_KEY))
        .ok()
        .flatten()
        .map(|entries| entries.len())
        .unwrap_or(0)
}

fn read_log(tree: &Tree) -> Vec<String> {
    tree.blackboard()
        .get(&Key::<Vec<String>>::new(LOG_KEY))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn append_tree_log(tree: &mut Tree, line: impl Into<String>) -> Result<(), Error> {
    let mut entries = read_log(tree);
    entries.push(line.into());
    tree.blackboard_mut()
        .set(&Key::<Vec<String>>::new(LOG_KEY), entries)?;
    Ok(())
}

fn enemy_turn(tree: &mut Tree) -> Result<(), Error> {
    let enemy_hp = tree
        .blackboard()
        .get(&Key::<i32>::new("enemy_hp"))?
        .unwrap_or(0);
    if enemy_hp <= 0 {
        return Ok(());
    }
    let enemy_attack = tree
        .blackboard()
        .get(&Key::<i32>::new("enemy_attack"))?
        .unwrap_or(0);
    let shield = tree
        .blackboard()
        .get(&Key::<i32>::new("shield"))?
        .unwrap_or(0);
    let hp = tree
        .blackboard()
        .get(&Key::<i32>::new("player_hp"))?
        .unwrap_or(0);
    let damage = (enemy_attack - shield).max(0);
    let new_hp = (hp - damage).max(0);
    tree.set_blackboard(&Key::<i32>::new("player_hp"), new_hp)?;
    tree.set_blackboard(&Key::<i32>::new("shield"), 0)?;
    append_tree_log(
        tree,
        format!("敌人反击：护盾抵消 {shield}，实际伤害 {damage}，指挥官生命 {hp} -> {new_hp}"),
    )?;
    Ok(())
}

fn main() -> Result<(), Error> {
    // All initial battle state lives in the strongly typed blackboard; port field names are the blackboard keys.
    let mut initial = Blackboard::new();
    initial.set(&Key::<i32>::new("player_hp"), 100)?;
    initial.set(&Key::<i32>::new("player_mp"), 45)?;
    initial.set(&Key::<i32>::new("potions"), 1)?;
    initial.set(&Key::<i32>::new("shield"), 0)?;
    initial.set(&Key::<bool>::new("empowered"), false)?;
    initial.set(&Key::<i32>::new("attack_power"), 16)?;
    initial.set(&Key::<i32>::new("enemy_hp"), 150)?;
    initial.set(&Key::<i32>::new("enemy_attack"), 20)?;
    initial.set(&Key::<i32>::new("fireball_cost"), 30)?;
    initial.set(&Key::<i32>::new("fireball_damage"), 45)?;
    initial.set(&Key::<i32>::new("empower_cost"), 15)?;
    initial.set(&Key::<i32>::new("empower_bonus"), 8)?;
    initial.set(&Key::<i32>::new("potion_heal"), 45)?;
    initial.set(&Key::<i32>::new("shield_gain"), 20)?;
    initial.set(&Key::<i32>::new("defend_regen"), 12)?;
    initial.set(&Key::<i32>::new("defend_mp_gain"), 12)?;
    initial.set(&Key::<Vec<String>>::new(LOG_KEY), Vec::new())?;

    let tree_root = reactive_fallback()
        .named("battle_commander")
        .child(
            seq()
                .named("emergency")
                .child(node(PlayerLowHealth::default()))
                .child(
                    fallback()
                        .named("heal_or_defend")
                        .child(
                            seq()
                                .named("use_potion")
                                .child(node(HasPotion::default()))
                                .child(node(DrinkPotion::default())),
                        )
                        .child(node(Defend::default())),
                ),
        )
        .child(
            seq()
                .named("execute_fireball")
                .child(node(CanCastFireball::default()))
                .child(node(CastFireball::default())),
        )
        .child(
            seq()
                .named("empower")
                .child(node(NeedsEmpower::default()))
                .child(node(Empower::default())),
        )
        .child(
            seq()
                .named("basic_attack")
                .child(node(EnemyAlive::default()))
                .child(node(BasicAttack::default())),
        )
        .child(node(Defend::default()));

    let mut tree = TreeBuilder::new()
        .with_blackboard(initial)
        .build(tree_root)?;
    println!("=== 战斗开始：行为树指挥官 vs 狂暴魔像 ===");

    const MAX_ROUNDS: u32 = 30;
    let mut victory = false;
    for round in 1..=MAX_ROUNDS {
        let hp = tree
            .blackboard()
            .get(&Key::<i32>::new("player_hp"))?
            .unwrap_or(0);
        let mp = tree
            .blackboard()
            .get(&Key::<i32>::new("player_mp"))?
            .unwrap_or(0);
        let enemy_hp = tree
            .blackboard()
            .get(&Key::<i32>::new("enemy_hp"))?
            .unwrap_or(0);
        println!("\n--- 第 {round} 回合：指挥官 HP={hp} MP={mp} | 敌人 HP={enemy_hp} ---");

        if enemy_hp <= 0 || hp <= 0 {
            break;
        }
        let before_log = log_len(&tree);
        let _state = tree.tick_once()?;
        let logs = read_log(&tree);
        assert!(logs.len() > before_log, "commander must take an action");
        for line in &logs[before_log..] {
            println!("[指挥官] {line}");
        }
        let after_enemy = tree
            .blackboard()
            .get(&Key::<i32>::new("enemy_hp"))?
            .unwrap_or(0);

        if after_enemy <= 0 {
            println!("\n🏆 战斗胜利：敌人在第 {round} 回合被击败！");
            victory = true;
            break;
        }

        let before_enemy_turn = log_len(&tree);
        enemy_turn(&mut tree)?;
        let logs = read_log(&tree);
        for line in &logs[before_enemy_turn..] {
            println!("[敌人] {line}");
        }
        let hp = tree
            .blackboard()
            .get(&Key::<i32>::new("player_hp"))?
            .unwrap_or(0);
        if hp <= 0 {
            println!("\n💀 战斗失败：指挥官倒下了。");
            break;
        }
    }

    let logs = read_log(&tree);
    let hp = tree
        .blackboard()
        .get(&Key::<i32>::new("player_hp"))?
        .unwrap_or(0);
    let mp = tree
        .blackboard()
        .get(&Key::<i32>::new("player_mp"))?
        .unwrap_or(0);
    let potions = tree
        .blackboard()
        .get(&Key::<i32>::new("potions"))?
        .unwrap_or(0);
    println!(
        "\n=== 战斗结束：HP={hp} MP={mp} 剩余药水={potions} 日志条数={} ===",
        logs.len()
    );
    assert!(victory, "expected the battle commander AI to win");
    Ok(())
}
