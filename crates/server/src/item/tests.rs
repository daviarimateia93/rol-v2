use super::*;

fn stack(id: u16, quantity: u16) -> ItemStack {
    ItemStack::new(
        StackDefinition {
            id,
            limit: 10,
            kind: StackKind::Material,
        },
        quantity,
    )
    .unwrap()
}

fn quantity(inventory: Inventory, slot: usize) -> u16 {
    inventory.state().bag[slot]
        .and_then(BagEntry::stack)
        .map_or(0, ItemStack::quantity)
}

#[test]
fn inventory_pickup_fills_matching_stacks_then_free_slots() {
    let mut inventory = Inventory::default();
    inventory.collect_stack(stack(1, 9)).unwrap();
    inventory.collect_stack(stack(2, 1)).unwrap();
    inventory.collect_stack(stack(1, 12)).unwrap();
    assert_eq!(
        [0, 1, 2, 3].map(|slot| quantity(inventory, slot)),
        [10, 1, 10, 1]
    );
    assert_eq!(inventory.state().revision, 3);
}

#[test]
fn inventory_pickup_is_atomic_when_capacity_is_insufficient() {
    let mut inventory = Inventory::default();
    inventory.collect_stack(stack(1, 9)).unwrap();
    for id in 2..=BAG_SLOTS as u16 {
        inventory.collect_stack(stack(id, 10)).unwrap();
    }
    let before = inventory;
    assert_eq!(
        inventory.collect_stack(stack(1, 2)),
        Err(InventoryDenial::BagFull)
    );
    assert_eq!(inventory, before);
    inventory.collect_stack(stack(1, 1)).unwrap();
    assert_eq!(quantity(inventory, 0), 10);
}

#[test]
fn ammunition_transfers_are_atomic() {
    let mut inventory = Inventory::default();
    let round = |id, category, quantity| {
        ItemStack::new(
            StackDefinition {
                id,
                limit: 10,
                kind: StackKind::Ammunition {
                    category,
                    quality: 2,
                },
            },
            quantity,
        )
        .unwrap()
    };
    let arrow = AmmoCategory::Arrow;
    let shell = AmmoCategory::Shell;
    for rounds in [round(1, arrow, 8), round(2, arrow, 9), round(3, shell, 1)] {
        inventory.collect_stack(rounds).unwrap();
    }
    inventory.load(0, 1).unwrap();
    inventory.collect_stack(round(1, arrow, 6)).unwrap();
    inventory.load(0, 1).unwrap();
    assert_eq!(quantity(inventory, 0), 4);
    assert_eq!(inventory.loaded(arrow).unwrap().quantity(), 10);
    inventory.load(2, 3).unwrap();
    for id in 4..=17 {
        inventory.collect_stack(stack(id, 10)).unwrap();
    }
    inventory.load(1, 2).unwrap();
    let before = inventory;
    assert_eq!(inventory.unload(arrow, 2), Err(InventoryDenial::BagFull));
    assert_eq!(inventory, before);
    assert_eq!(quantity(inventory, 1), 10);
    assert_eq!(inventory.loaded(shell), Some(round(3, shell, 1)));
}

#[test]
fn confirmed_discard_frees_only_the_expected_bag_slot() {
    let mut inventory = Inventory::default();
    inventory.collect_stack(stack(1, 9)).unwrap();
    let before = inventory;
    assert_eq!(
        inventory.discard(
            0,
            BagEntryIdentity::Stack {
                definition: 1,
                quantity: 8
            }
        ),
        Err(InventoryDenial::StaleEntry)
    );
    assert_eq!(inventory, before);
    let expected = BagEntry::Stack(stack(1, 9));
    assert_eq!(inventory.discard(0, expected.identity()), Ok(expected));
    assert_eq!(quantity(inventory, 0), 0);
    assert_eq!(inventory.state().revision, 2);
}
