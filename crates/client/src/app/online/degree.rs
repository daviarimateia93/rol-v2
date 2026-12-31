//! Private equipment selection and confirmations for the inventory panel.

use std::collections::BTreeMap;

use rol_data::{RefinementStep, WeaponFamily};
use rol_protocol::{Action, BagEntry, CommandOutcome, EquipmentAction, ItemState, SocketState};

use super::Online;
use crate::ui::{EquipmentDetail, UpgradeButton};

#[derive(Default)]
pub(super) struct DegreePanel {
    definitions: BTreeMap<u16, (u16, u16, WeaponFamily)>,
    schedules: BTreeMap<u16, Vec<RefinementStep>>,
    pub(super) selected: Option<u64>,
    pub(super) prompt: Option<Action>,
    pub(super) pending: Option<u64>,
    pub(super) actions: [Option<Action>; 3],
    pub(super) feedback: Option<CommandOutcome>,
    lines: [String; 3],
    confirmation: [String; 3],
}

impl DegreePanel {
    pub(super) fn load(&mut self, tables: &rol_data::Tables) {
        self.definitions = tables
            .items()
            .iter()
            .filter_map(|item| {
                let degree = item.degree?;
                Some((
                    item.id,
                    (degree.maximum, degree.schedule, item.weapon.family),
                ))
            })
            .collect();
        self.schedules = tables
            .refinement()
            .iter()
            .map(|schedule| (schedule.id, schedule.steps.clone()))
            .collect();
    }

    pub(super) fn view(&self) -> Option<EquipmentDetail<'_>> {
        self.selected.map(|_| EquipmentDetail {
            lines: self.lines.each_ref().map(String::as_str),
            actions: self
                .actions
                .map(|action| action.is_some() && self.pending.is_none()),
            prompt: self.prompt.map(|_| &self.confirmation),
        })
    }
}

impl Online {
    pub(super) fn select_equipment(&mut self, item: u64) {
        let panel = &mut self.degree;
        if panel.pending.is_some() {
            return;
        }
        panel.selected = (panel.selected != Some(item)).then_some(item);
        panel.prompt = None;
        panel.feedback = None;
        self.refresh_degree();
    }

    pub(super) fn equipment_feedback(&mut self, request: u64, outcome: CommandOutcome) -> bool {
        if self.degree.pending != Some(request) {
            return false;
        }
        self.degree.pending = None;
        self.degree.feedback = Some(outcome);
        self.refresh_degree();
        true
    }

    fn inventory_item(&self, instance: u64) -> Option<ItemState> {
        self.inventory
            .main_hand
            .into_iter()
            .chain(
                self.inventory
                    .bag
                    .iter()
                    .flatten()
                    .filter_map(|entry| entry.equipment()),
            )
            .find(|item| item.instance == instance)
    }

    pub(super) fn refresh_degree(&mut self) {
        let Some(selected) = self.degree.selected else {
            return;
        };
        let Some(item) = self.inventory_item(selected) else {
            self.degree.selected = None;
            self.degree.prompt = None;
            self.degree.actions = [None; 3];
            return;
        };
        let Some(labels) = &self.skill_labels else {
            return;
        };
        let Some(&(maximum, schedule, family)) = self.degree.definitions.get(&item.definition)
        else {
            self.degree.selected = None;
            return;
        };
        let steps = self
            .degree
            .schedules
            .get(&schedule)
            .map_or(&[][..], Vec::as_slice);
        let name = self
            .item_names
            .get(&item.definition)
            .map_or("", String::as_str);
        let mut socket = match item.socket {
            SocketState::Absent => labels.no_socket.clone(),
            SocketState::Empty => labels.empty_socket.clone(),
            SocketState::Filled(gem) => {
                let name = self.item_names.get(&gem).map_or("", String::as_str);
                match self.supplies.get(&gem).map(|gem| gem.kind) {
                    Some(rol_data::SupplyKind::Gem { hit, .. }) => {
                        format!("{name} +{hit} {}", labels.hit_short)
                    }
                    _ => name.to_owned(),
                }
            }
        };
        if self
            .inventory
            .main_hand
            .is_some_and(|hand| hand.instance == item.instance)
            && let Some(progression) = self.inventory.progression
        {
            use std::fmt::Write as _;
            write!(socket, " | {} {}", labels.hit_short, progression.hit)
                .expect("formatting into a string succeeds");
        }
        let bonus = item
            .grade
            .checked_sub(1)
            .and_then(|grade| steps.get(usize::from(grade)));
        let (attack, hit) = bonus.map_or((0, 0), |step| (step.attack, step.hit));
        let status = if self.degree.pending.is_some() {
            labels.pending.as_str()
        } else {
            match self.degree.feedback {
                Some(CommandOutcome::Equipment { outcome, .. }) => {
                    &labels.upgrade_outcome[outcome as usize]
                }
                Some(CommandOutcome::Refused(reason)) => labels.denial(reason),
                _ => name,
            }
        };
        self.degree.lines = [
            status.to_owned(),
            format!(
                "{} {}/{maximum} +{} {}+{attack} {}+{hit}",
                if item.condition == 0 {
                    &labels.broken
                } else {
                    &labels.condition
                },
                item.condition,
                item.grade,
                labels.attack_short,
                labels.hit_short
            ),
            socket,
        ];

        let step = steps.get(usize::from(item.grade));
        let gem = self
            .inventory
            .bag
            .iter()
            .enumerate()
            .find_map(|(slot, entry)| {
                let stack = entry.and_then(BagEntry::stack)?;
                match self.supplies.get(&stack.definition)?.kind {
                    rol_data::SupplyKind::Gem { families, .. } if families.allows(family) => {
                        Some((slot as u8, stack.definition))
                    }
                    _ => None,
                }
            });
        let request = |action| Action::ModifyEquipment {
            item: item.instance,
            action,
        };
        self.degree.actions = [
            (item.condition > 0 && step.is_some())
                .then(|| request(EquipmentAction::Refine { grade: item.grade })),
            gem.filter(|_| item.condition > 0 && item.socket == SocketState::Empty)
                .map(|(slot, definition)| request(EquipmentAction::Socket { slot, definition })),
            (item.repair_quote > 0).then(|| {
                request(EquipmentAction::Repair {
                    quote: item.repair_quote,
                })
            }),
        ];
        if let Some(prompt) = self.degree.prompt {
            if !self.degree.actions.contains(&Some(prompt)) {
                self.degree.prompt = None;
                self.degree.feedback = Some(CommandOutcome::Refused(
                    rol_protocol::CommandRefusal::StaleEquipment,
                ));
                self.degree.lines[0] = labels
                    .denial(rol_protocol::CommandRefusal::StaleEquipment)
                    .to_owned();
                return;
            }
            let Action::ModifyEquipment { action, .. } = prompt else {
                return;
            };
            self.degree.confirmation = match action {
                EquipmentAction::Refine { grade } => {
                    let step = step.expect("available refine has a row");
                    let mut cost = step.material.map_or_else(String::new, |material| {
                        let name = self
                            .item_names
                            .get(&material.definition)
                            .map_or("", String::as_str);
                        format!("{} {name}", material.quantity)
                    });
                    if step.coins > 0 {
                        if !cost.is_empty() {
                            cost.push_str(" + ");
                        }
                        cost.push_str(&format!("{} {}", step.coins, labels.coins));
                    }
                    let chance = labels.decimal(format!("{}", f64::from(step.chance) / 100.0));
                    let risk = if step.chance < 10_000 {
                        format!("{} +{}", labels.failure_grade, grade - step.downgrade)
                    } else {
                        String::new()
                    };
                    [
                        format!("{} +{}  {chance}%", labels.upgrade[0], grade + 1),
                        cost,
                        risk,
                    ]
                }
                EquipmentAction::Socket { definition, .. } => [
                    format!(
                        "{} {}",
                        labels.upgrade[1],
                        self.item_names.get(&definition).map_or("", String::as_str)
                    ),
                    labels.gem_permanent.clone(),
                    String::new(),
                ],
                EquipmentAction::Repair { quote } => [
                    labels.upgrade[2].clone(),
                    format!("{quote} {}", labels.coins),
                    format!("{}/{maximum} > {maximum}", item.condition),
                ],
            };
        }
    }

    pub(super) fn equipment_action(&self, button: UpgradeButton) -> Option<Action> {
        if self.degree.pending.is_some() {
            return None;
        }
        self.degree.actions[button as usize]
    }
}
