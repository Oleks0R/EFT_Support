//! Рівні довіри, до яких належать квести: у json.tarkov.dev частина з них має лише безіменний лічильник.
//! Звірено з вікі: кожен лічильник відповідає одному торговцю й одному рівню довіри.

/// Лічильник гри (`variableId`) → рівень довіри, квести якого він рахує.
const COUNTERS: &[(&str, i64)] = &[
    ("6a20540cf1b67a977cc5a088", 1),
    ("6a2688488bba18e0b0187a04", 2),
    ("6a3171c927ca9591bf4db1c4", 1),
    ("6a32651a811905ed0cac0973", 3),
    ("6a326525789ae12ecb0b2807", 4),
    ("6a3c0fefbea2d2ad581c090b", 2),
    ("6a3cf95c6b35530c4a4f532e", 3),
    ("6a3d1c0990e9ffe15463e961", 4),
    ("6a43a01ccc83aceedd35f09c", 1),
    ("6a43a095bfef0cd74c298963", 2),
    ("6a43a13633c97d216dfc85de", 3),
    ("6a43a16dde81644a7951f31b", 4),
    ("6a4b339f18db62e03b4f7ded", 1),
    ("6a4b4e6a30dac4b01af220aa", 2),
    ("6a4b9c9a60b56d421cceea18", 3),
    ("6a4e4ab3ecd1145894d00990", 1),
    ("6a4e4aed3ded7a18126603f6", 2),
    ("6a4e4b28629dc64c4001967c", 3),
    ("6a56925b1c30ba5a77c7c518", 4),
    ("6a59f3ba06c8949abad30871", 1),
    ("6a5a111de1f417ac80a163e5", 2),
    ("6a5a115181116e807b55f258", 3),
    ("6a5a1192efde11cc7105b18f", 4),
    ("6a5ba40fe5c4eaef5610f232", 1),
    ("6a5ba450a7851e16ce0bde44", 2),
    ("6a5ba48b8cfd0bddb3d4d2e1", 3),
    ("6a5ba4c57cbb93b629051591", 4),
];

/// Стартові квести без жодної умови в даних → їхній рівень довіри.
const QUESTS: &[(&str, i64)] = &[
    ("5936d90786f7742b1420ba5b", 1),
    ("59c512ad86f7741f0d09de9b", 2),
    ("5a0327ba86f77456b9154236", 1),
    ("5a27bafb86f7741c73584017", 1),
    ("5a68661a86f774500f48afb0", 1),
    ("5d24b81486f77439c92d6ba8", 1),
    ("5d25e2e286f77444001e2e48", 2),
    ("5fd9fad9c1ce6b1a3b486d00", 1),
    ("600302d73b897b11364cd161", 1),
    ("60c0c018f7afb4354815096a", 2),
    ("60e71b9bbd90872cb85440f3", 2),
    ("6391359b9444fb141f4e6ee6", 2),
    ("639136d68ba6894d155e77cf", 2),
    ("64e7b971f9d6fa49d6769b44", 2),
    ("64e7b9bffd30422ed03dad38", 2),
    ("657315df034d76585f032e01", 1),
    ("6578eb36e5020875d64645cd", 2),
    ("669fa399033a3ce9870338a8", 2),
    ("66b38c7bf85b8bf7250f9cb6", 1),
    ("6752f6d83038f7df520c83e8", 2),
    ("675c1d6d59b0575973008fc7", 1),
];

fn find(list: &[(&str, i64)], id: &str) -> i64 {
    list.iter().find(|x| x.0 == id).map_or(0, |x| x.1)
}

/// 0 — рівень невідомий.
pub fn of_counter(id: &str) -> i64 {
    find(COUNTERS, id)
}

pub fn of_quest(id: &str) -> i64 {
    find(QUESTS, id)
}

/// Квести, вилучені з гри: tarkov.dev їх ще віддає, а вікі позначає як «Historical content».
const REMOVED: &[&str] = &[
    "596a204686f774576d4c95de", // sanitary-standards-part-2
    "5a27d2af86f7744e1115b323", // friend-from-the-west-part-2
    "59c93e8e86f7742a406989c4", // loyalty-buyout
    "5a27ba9586f7741b543d8e85", // spa-tour-part-6
    "5ac3460c86f7742880308185", // farming-part-2
    "5ac3479086f7742880308199", // insider
    "5a03173786f77451cb427172", // spa-tour-part-2
    "5ae448a386f7744d3730fff0", // only-business
    "63ab180c87413d64ae0ac20a", // dangerous-road
    "5ac346cf86f7741d63233a02", // signal-part-3
    "5ac346e886f7741d6118b99b", // signal-part-4
    "639135b04ed9512be67647d7", // glory-to-cpsu-part-1
    "5d25e2a986f77409dd5cdf2a", // the-survivalist-path-combat-medic
    "5d6fb2c086f77449da599c24", // an-apple-a-day-keeps-the-doctor-away
    "5a27bb5986f7741dfb660900", // cargo-x-part-3
    "5d25e48d86f77408251c4bfb", // shady-business
    "5ede567cfa6dc072ce15d6e3", // the-bunker-part-2
    "6179acbdc760af5ad2053585", // easy-job-part-2
    "5b47876e86f7744d1c353205", // the-blood-of-war-part-2
    "5c0d0d5086f774363760aef2", // athlete
    "639135cd8ba6894d155e77cb", // house-arrest-part-2
    "5c12452c86f7744b83469073", // perfect-mediator
    "5c0bdb5286f774166e38eed4", // flint
    "5c0be5fc86f774467a116593", // private-clinic
    "64e7b99017ab941a6f7bf9d7", // gendarmerie-mall-cop
    "64e7b9a4aac4cd0a726562cb", // gendarmerie-tickets-please
    "5d6fbc2886f77449d825f9d3", // mentor
    "596a101f86f7741ddb481582", // kind-of-sabotage
    "5ae4499a86f77449783815db", // charisma-brings-success
    "5ae449a586f7744bde357696", // no-fuss-needed
    "6573387d0b26ed4fde798de3", // pets-wont-need-it-part-2
    "675c04f4db8807b75d0f38e8", // closer-to-the-people
    "675c1ec7a46173572a0bf20a", // rite-of-passage
];

/// Умови, яких немає в json.tarkov.dev (за вікі): квест → що його відкриває.
const EXTRA: &[(&str, &str)] = &[
    ("69c26c07683c9831020018c7", "boreas"),
    ("69ce204c8702b378f9091e4b", "boreas"),
    ("69ce1de03e15cd80bd06f6c9", "boreas"),
    ("69ce21e990144e437802b1e0", "boreas"),
    ("69ce1cfb298a6529b30d712b", "boreas"),
    ("666314b4d7f171c4c20226c3", "eod"),
];

/// Другий варіант того самого квесту: гра дає лише один із них.
pub fn twin(id: &str) -> Option<&'static str> {
    // «Тарковський стрілець. Частина 5»: на Митниці або на Вулицях.
    match id {
        "5bc4826c86f774106d22d88b" => Some("5bc4836986f7740c0152911c"),
        "5bc4836986f7740c0152911c" => Some("5bc4826c86f774106d22d88b"),
        _ => None,
    }
}

/// Квест, здача якого провалює цей, хоч у даних такого зв'язку немає.
pub fn failed_after(id: &str) -> Option<&'static str> {
    match id {
        // «Складний вибір» провалюється від убивства Санітара, а саме його вимагає
        // «Шлях мисливця. Садист», без якого цей квест і не взяти.
        "5edac34d0bb72a50635c2bfa" => Some("5edab4b1218d181e29451435"),
        _ => None,
    }
}

pub fn is_removed(id: &str) -> bool {
    REMOVED.contains(&id)
}

pub fn extra(id: &str) -> &'static str {
    EXTRA.iter().find(|x| x.0 == id).map_or("", |x| x.1)
}
