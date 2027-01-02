//! Що нового у версіях: показується один раз після оновлення (див. `app/intro.rs`).
//! Новий випуск — новий запис зверху; тест не дасть забути про поточну версію.

use crate::i18n::{self, Lang};
use crate::updater::is_newer;

pub struct Release {
    pub version: &'static str,
    /// (українською, англійською, російською)
    changes: &'static [(&'static str, &'static str, &'static str)],
}

impl Release {
    pub fn lines(&self) -> impl Iterator<Item = &'static str> {
        let lang = i18n::current();
        self.changes.iter().map(move |c| match lang {
            Lang::Uk => c.0,
            Lang::En => c.1,
            Lang::Ru => c.2,
        })
    }
}

/// Від найновішої до найстарішої.
const RELEASES: &[Release] = &[
    Release {
        version: "0.4.42",
        changes: &[
            (
                "Нова вкладка «Вікі»: пошук по всій Escape from Tarkov Wiki і статті прямо в застосунку, російською або англійською.",
                "New Wiki tab: search the whole Escape from Tarkov Wiki and read articles right in the app, in Russian or English.",
                "Новая вкладка «Вики»: поиск по всей Escape from Tarkov Wiki и статьи прямо в приложении, на русском или английском.",
            ),
            (
                "Вікі: закладки, нещодавні статті та читання вже відкритих статей без інтернету.",
                "Wiki: bookmarks, recent articles and offline reading of articles you have opened.",
                "Вики: закладки, недавние статьи и чтение уже открытых статей без интернета.",
            ),
            (
                "Кнопки Wiki у квестах, предметах, ключах і на мапі відкривають статтю в застосунку, а зі статті можна перейти до ціни, квесту, боса чи мапи.",
                "Wiki buttons at quests, items, keys and on the map open the article in the app, and from an article you can jump to the price, quest, boss or map.",
                "Кнопки Wiki в квестах, предметах, ключах и на карте открывают статью в приложении, а из статьи можно перейти к цене, квесту, боссу или карте.",
            ),
        ],
    },
    Release {
        version: "0.4.41",
        changes: &[
            (
                "Мапи: натисніть на замок, щоб побачити, який ключ потрібен, скільки він коштує і що всередині.",
                "Maps: click a lock to see which key it needs, what the key costs and what is inside.",
                "Карты: нажмите на замок, чтобы увидеть, какой ключ нужен, сколько он стоит и что внутри.",
            ),
            (
                "Мапи: у віконці дверей видно квести, для яких потрібен ключ, і можна позначити, що він у вас є.",
                "Maps: the door window lists the quests that need the key and lets you mark that you have it.",
                "Карты: в окошке двери видны квесты, для которых нужен ключ, и можно отметить, что он у вас есть.",
            ),
            (
                "Кнопка «Відкрити квест» на мапі та в інших вкладках тепер відкриває саме вибраний квест.",
                "The “Open quest” button on the map and in other tabs now opens the quest you picked.",
                "Кнопка «Открыть квест» на карте и в других вкладках теперь открывает именно выбранный квест.",
            ),
        ],
    },
    Release {
        version: "0.4.40",
        changes: &[
            (
                "Квести: прибрано застарілі вимоги рівня у понад 200 квестів, зокрема «Конвоир» і «Непреклонный».",
                "Quests: outdated level requirements removed from more than 200 quests, including “Escort” and “Relentless”.",
                "Квесты: убраны устаревшие требования уровня у более чем 200 квестов, в том числе «Конвоир» и «Непреклонный».",
            ),
            (
                "Квести: пошук за назвою знаходить будь-який квест — і виконаний, і ще закритий, і квест іншої фракції.",
                "Quests: searching by name finds any quest, including completed, locked and other-faction ones.",
                "Квесты: поиск по названию находит любой квест — и выполненный, и ещё закрытый, и квест другой фракции.",
            ),
            (
                "Додано новорічні квести, а для режиму «Сезон» — зимові.",
                "New Year quests added, plus winter quests for the Season mode.",
                "Добавлены новогодние квесты, а для режима «Сезон» — зимние.",
            ),
            (
                "Квести «Новое начало» підписано номером престижу, а «На поводу» та «Из этого бизнеса не уходят» мають російські назви.",
                "“New Beginning” quests now show their prestige number, and several new quests have Russian names.",
                "Квесты «Новое начало» подписаны номером престижа, а «На поводу» и «Из этого бизнеса не уходят» получили русские названия.",
            ),
        ],
    },
    Release {
        version: "0.4.39",
        changes: &[
            (
                "Квести: повернулися 19 квестів, які зникли з PvP, зокрема «На світло» і «Загладити провину».",
                "Quests: 19 quests that had disappeared from PvP are back, including “To the Light” and “Make Amends”.",
                "Квесты: вернулись 19 квестов, которые пропали из PvP, в том числе «На свет» и «Загладить вину».",
            ),
            (
                "Квести: лічильник «+» і «−» біля кроків, де треба вбити чи принести кілька. Набралося — крок позначається сам.",
                "Quests: a “+” and “−” counter at steps that need several kills or items. When the number is reached, the step is marked by itself.",
                "Квесты: счётчик «+» и «−» у шагов, где нужно убить или принести несколько. Набралось — шаг отмечается сам.",
            ),
            (
                "Квести: кнопка «Рівні торговців». Вкажіть рівні довіри й репутацію — і «Доступні» покаже лише те, що справді можна взяти.",
                "Quests: the “Trader levels” button. Set loyalty levels and reputation, and “Available” hides quests you cannot take yet.",
                "Квесты: кнопка «Уровни торговцев». Укажите уровни лояльности и репутацию — и «Доступные» скроет квесты, которые ещё нельзя взять.",
            ),
            (
                "Нові квести з вікі: кроки перекладено українською та російською, для більшості є приблизні точки на мапі.",
                "New quests from the wiki: steps are translated into Ukrainian and Russian, and most have approximate points on the map.",
                "Новые квесты с вики: шаги переведены на украинский и русский, для большинства есть примерные точки на карте.",
            ),
            (
                "Резервні копії прогресу: щодня, з автоматичним відновленням, якщо файл пошкодиться. Відновити вручну можна в налаштуваннях.",
                "Progress backups: made daily, with automatic recovery if the file gets damaged. You can restore one by hand in the settings.",
                "Резервные копии прогресса: ежедневно, с автоматическим восстановлением, если файл повредится. Восстановить вручную можно в настройках.",
            ),
            (
                "План рейду коротший: квести без точок на мапі зібрано в одну картку. Мапи, ключі та квести краще вміщаються у вузьке вікно.",
                "A shorter raid plan: quests without points on the map are gathered in one card. Maps, keys and quests fit narrow windows better.",
                "План рейда короче: квесты без точек на карте собраны в одну карточку. Карты, ключи и квесты лучше помещаются в узкое окно.",
            ),
        ],
    },
    Release {
        version: "0.4.38",
        changes: &[(
            "Квести: у кроках видно, скільки треба вбити чи принести, — в описі квесту, у плані рейду та на екрані рейду.",
            "Quests: steps show how many to kill or bring — in the quest description, the raid plan and the raid screen.",
            "Квесты: в шагах видно, сколько нужно убить или принести, — в описании квеста, в плане рейда и на экране рейда.",
        )],
    },
    Release {
        version: "0.4.37",
        changes: &[
            (
                "Квести: додано 25 квестів, яких немає в tarkov.dev: гілки «To the Light» і «Make Amends», нові квести водія БТР та інші. Їх опис береться з вікі англійською, а виконані треба позначати вручну.",
                "Quests: added 25 quests missing from tarkov.dev: the “To the Light” and “Make Amends” chains, new BTR Driver quests and more. They are described from the wiki, and you mark them done by hand.",
                "Квесты: добавлено 25 квестов, которых нет в tarkov.dev: ветки «To the Light» и «Make Amends», новые квесты водителя БТР и другие. Их описание берётся с вики на английском, а выполненные нужно отмечать вручную.",
            ),
            (
                "Квести: застосунок щогодини звіряє з tarkov.dev увесь список вікі, тому нові квести з'являтимуться швидше.",
                "Quests: every hour the app compares the whole wiki list with tarkov.dev, so new quests appear sooner.",
                "Квесты: приложение каждый час сверяет с tarkov.dev весь список вики, поэтому новые квесты будут появляться быстрее.",
            ),
        ],
    },
    Release {
        version: "0.4.36",
        changes: &[
            (
                "Ключі: список «Усі ключі» з цінами, квестами, для яких вони потрібні, і місцем дверей. Клік по ключу відкриває картку зі шматком мапи.",
                "Keys: the “All keys” list with prices, the quests that need them and where the doors are. A click on a key opens a card with a piece of the map.",
                "Ключи: список «Все ключи» с ценами, квестами, для которых они нужны, и местом дверей. Клик по ключу открывает карточку с куском карты.",
            ),
            (
                "Мапи: на Розв'язці й Березі супутникова мапа тепер показує плани верхніх поверхів, а на Березі ще й підземного рівня.",
                "Maps: on Interchange and Shoreline the satellite map now shows plans of the upper floors, and on Shoreline of the underground level too.",
                "Карты: на Развязке и Берегу спутниковая карта теперь показывает планы верхних этажей, а на Берегу ещё и подземного уровня.",
            ),
        ],
    },
    Release {
        version: "0.4.35",
        changes: &[
            (
                "Квести: окремі кроки можна позначати виконаними — в описі квесту, у плані рейду, на екрані рейду та у віконці точки на мапі.",
                "Quests: single steps can be marked as done — in the quest details, the raid plan, the raid screen and the point window on the map.",
                "Квесты: отдельные шаги можно отмечать выполненными — в описании квеста, в плане рейда, на экране рейда и в окошке точки на карте.",
            ),
            (
                "Точки виконаних кроків зникають з мапи, а їхні ключі й предмети — зі списку «Що взяти».",
                "Points of finished steps disappear from the map, and their keys and items from the list of what to take.",
                "Точки выполненных шагов исчезают с карты, а их ключи и предметы — из списка «Что взять».",
            ),
        ],
    },
    Release {
        version: "0.4.34",
        changes: &[
            (
                "Мапи: маршрути БТР на Лісі та Вулицях. Порядок зупинок узято з файлів гри, шлях дорогами приблизний.",
                "Maps: BTR routes on Woods and Streets. The order of stops comes from the game files, the path along the roads is approximate.",
                "Карты: маршруты БТР на Лесу и Улицах. Порядок остановок взят из файлов игры, путь по дорогам приблизительный.",
            ),
            (
                "Мапи: іконки для виходів, переходів, спавнів, дверей, небезпек і 15 видів контейнерів. Кожен вид контейнерів можна сховати окремо.",
                "Maps: icons for exits, transits, spawns, doors, hazards and 15 kinds of containers. Each kind of container can be hidden separately.",
                "Карты: иконки для выходов, переходов, спавнов, дверей, опасностей и 15 видов контейнеров. Каждый вид контейнеров можно скрыть отдельно.",
            ),
            (
                "«Екран рейду» більше не закриває список локацій і точок ліворуч.",
                "The raid screen no longer hides the list of locations and points on the left.",
                "«Экран рейда» больше не закрывает список локаций и точек слева.",
            ),
        ],
    },
    Release {
        version: "0.4.32",
        changes: &[
            (
                "«План рейду»: квести поділено на дві колонки. Ліворуч ті, для яких потрібна лише вибрана локація, праворуч ті, що зачіпають різні локації, з переліком цих локацій.",
                "Raid plan: quests are split into two columns. On the left are those that need only the selected location, on the right those that involve several locations, with the locations listed.",
                "«План рейда»: квесты разделены на две колонки. Слева те, для которых нужна только выбранная локация, справа те, что затрагивают разные локации, с перечнем этих локаций.",
            ),
        ],
    },
    Release {
        version: "0.4.31",
        changes: &[
            (
                "Коло сектантів: «Крафт і бартер» → «Коло сектантів». 66 рецептів з відомим результатом, їхній час і вигода, а також найдешевші набори на 400 000 ₽. За даними Escape from Tarkov Wiki.",
                "Cultist Circle: Crafts and barters → Cultist Circle. 66 recipes with a known result, their time and profit, plus the cheapest sets worth ₽400,000. Based on the Escape from Tarkov Wiki.",
                "Круг сектантов: «Крафт и бартер» → «Круг сектантов». 66 рецептов с известным результатом, их время и выгода, а также самые дешёвые наборы на 400 000 ₽. По данным Escape from Tarkov Wiki.",
            ),
            (
                "Оновлення гри 1.4: нові квести (сезонні — в режимі «Сезон»), локація «Конец пути» і нові назви виходів. Поки нових квестів немає в tarkov.dev, їх опис береться з вікі англійською, а виконані треба позначати вручну.",
                "Game update 1.4: new quests (seasonal ones in Season mode), the End of the Line location and new exit names. Until tarkov.dev has the new quests, their text comes from the wiki, and completed ones must be marked by hand.",
                "Обновление игры 1.4: новые квесты (сезонные — в режиме «Сезон»), локация «Конец пути» и новые названия выходов. Пока новых квестов нет в tarkov.dev, их описание берётся с вики на английском, а выполненные нужно отмечать вручную.",
            ),
            (
                "Профіль гравця: клацніть плашку з рівнем і завантажте файл, збережений на сторінці профілю tarkov.dev. Побачите точний рівень, навички, рейди, спорядження й досягнення, а у схованці — яких навичок бракує.",
                "Player profile: click the level badge and load the file saved from your tarkov.dev profile page. You will see your exact level, skills, raids, gear and achievements, and which skills the hideout still needs.",
                "Профиль игрока: нажмите плашку с уровнем и загрузите файл, сохранённый на странице профиля tarkov.dev. Увидите точный уровень, навыки, рейды, снаряжение и достижения, а в убежище — каких навыков не хватает.",
            ),
        ],
    },
    Release {
        version: "0.4.30",
        changes: &[
            (
                "Скидання прогресу після вайпу: «Налаштування» → «Гра» → «Був вайп? Почати спочатку…». Програма шукає день вайпу в логах гри й залишає лише квести, взяті та здані після нього.",
                "Progress reset after a wipe: Settings → Game → “Wiped? Start over…”. The app looks for the wipe day in the game logs and keeps only the quests accepted and completed after it.",
                "Сброс прогресса после вайпа: «Настройки» → «Игра» → «Был вайп? Начать сначала…». Программа ищет день вайпа в логах игры и оставляет только квесты, взятые и сданные после него.",
            ),
            (
                "Скидання можна скасувати, доки програму не закрито. Інші режими гри воно не зачіпає.",
                "The reset can be undone until the app is closed. Other game modes are not affected.",
                "Сброс можно отменить, пока программа не закрыта. Другие режимы игры он не затрагивает.",
            ),
        ],
    },
    Release {
        version: "0.4.29",
        changes: &[
            (
                "Клік по виходу або переходу на мапі показує умови: хто може вийти, які ключі, предмети чи гроші потрібні, які рубильники ввімкнути. За даними Escape from Tarkov Wiki і tarkov.dev.",
                "Click an exit or a transit on the map to see its conditions: who can leave, which keys, items or money are needed, which levers to turn on. Based on the Escape from Tarkov Wiki and tarkov.dev.",
                "Клик по выходу или переходу на карте показывает условия: кто может выйти, какие ключи, предметы или деньги нужны, какие рубильники включить. По данным Escape from Tarkov Wiki и tarkov.dev.",
            ),
            (
                "Ті самі умови видно на вкладці «Інформація» мапи, якщо навести мишку на назву виходу.",
                "The same conditions appear on the map's «Information» tab when you hover over an exit name.",
                "Те же условия видны на вкладке «Информация» карты, если навести мышь на название выхода.",
            ),
        ],
    },
    Release {
        version: "0.4.28",
        changes: &[
            (
                "Під кроками квестів написано, де саме місце: будівля, поверх, кімната. Підказки є для 125 квестів, за даними Escape from Tarkov Wiki.",
                "Quest steps now say where exactly the place is: building, floor, room. Hints cover 125 quests and are based on the Escape from Tarkov Wiki.",
                "Под шагами квестов написано, где именно место: здание, этаж, комната. Подсказки есть для 125 квестов, по данным Escape from Tarkov Wiki.",
            ),
            (
                "Фото з eft.su показуються біля свого кроку. Якщо крок невідомий, відкрийте фото й виберіть його самі.",
                "Photos from eft.su appear next to their step. If the step is unknown, open the photo and choose it yourself.",
                "Фото с eft.su показываются у своего шага. Если шаг неизвестен, откройте фото и выберите его сами.",
            ),
            (
                "Виправлено посилання на eft.su для 29 квестів і назви поверхів на мапі «Развязки».",
                "Fixed eft.su links for 29 quests and the floor names on the Interchange map.",
                "Исправлены ссылки на eft.su для 29 квестов и названия этажей на карте «Развязки».",
            ),
        ],
    },
    Release {
        version: "0.4.27",
        changes: &[
            (
                "Фото місць в описі квесту з сайту eft.su. Увімкніть у «Налаштування» → «Дані»: фото завантажуються, коли ви відкриваєте квест, і зберігаються на вашому комп’ютері.",
                "Place photos from eft.su in the quest description. Turn them on in «Settings» → «Data»: photos are downloaded when you open a quest and stay on your computer.",
                "Фото мест в описании квеста с сайта eft.su. Включите в «Настройки» → «Данные»: фото загружаются, когда вы открываете квест, и хранятся на вашем компьютере.",
            ),
            (
                "Якщо для квесту на eft.su немає фото, застосунок про це скаже й дасть посилання на фото з вікі, коли вони там є.",
                "If eft.su has no photos for a quest, the app says so and links to the wiki photos when there are any.",
                "Если для квеста на eft.su нет фото, приложение скажет об этом и даст ссылку на фото с вики, когда они там есть.",
            ),
        ],
    },
    Release {
        version: "0.4.26",
        changes: &[
            (
                "На «Мапах» та екрані рейду видно всі квести локації, навіть без точок на мапі (напр., «убити ЧВК на Маяку»).",
                "«Maps» and the raid screen now list every quest of the location, even those without points on the map (e.g. «kill PMCs on Lighthouse»).",
                "На «Картах» и экране рейда видны все квесты локации, даже без точек на карте (напр., «убить ЧВК на Маяке»).",
            ),
            (
                "План рейду показує й квести, які ви могли взяти до появи логів. Кнопка «Позначити прийнятим» додає квест і його предмети в план.",
                "The raid plan also shows quests you may have accepted before the logs began. «Mark as accepted» adds the quest and its items to the plan.",
                "План рейда показывает и квесты, которые вы могли взять до появления логов. Кнопка «Отметить принятым» добавляет квест и его предметы в план.",
            ),
        ],
    },
    Release {
        version: "0.4.25",
        changes: &[
            (
                "Провалені квести тепер враховуються: вони мають стан «Провалено», не потрапляють у план рейду й відкривають квести, для яких потрібен провал.",
                "Failed quests now count: they show as «Failed», stay out of the raid plan and open the quests that need a failure.",
                "Проваленные квесты теперь учитываются: у них состояние «Провалено», они не попадают в план рейда и открывают квесты, для которых нужен провал.",
            ),
            (
                "Квести, які закрив інший квест (напр., «Складний вибір» після «Садиста»), позначаються проваленими самі. Решту можна позначити кнопкою «Провалено?».",
                "Quests closed by another quest (e.g. A Difficult Choice after Sadist) are marked as failed automatically. Mark the rest with the «Failed?» button.",
                "Квесты, которые закрыл другой квест (напр., «Сложный выбор» после «Садиста»), отмечаются проваленными сами. Остальные можно отметить кнопкой «Провалено?».",
            ),
        ],
    },
    Release {
        version: "0.4.24",
        changes: &[
            (
                "Клік по місцю в квесті чи сюжеті відкриває всю мапу лише з цією точкою. Її можна наближати й рухати.",
                "Clicking a place in a quest or the story opens the whole map with only that point. You can zoom and move it.",
                "Клик по месту в квесте или сюжете открывает всю карту только с этой точкой. Её можно приближать и двигать.",
            ),
            (
                "Мапа й кнопки кроку тепер під його текстом, а не праворуч. Відкрите фото не має блимати на OLED-екранах.",
                "The map and buttons of a step are now below its text, not on the right. An open photo should no longer flicker on OLED screens.",
                "Карта и кнопки шага теперь под его текстом, а не справа. Открытое фото не должно мигать на OLED-экранах.",
            ),
        ],
    },
    Release {
        version: "0.4.23",
        changes: &[
            (
                "«Сюжет» показує, що й де знайти: місце на мапі, потрібні предмети й ключі. Додано розділ «Борей», пропущені кроки й кінцівки «Квитка».",
                "Story now shows what to find and where: the place on the map, the items and keys you need. Added the Boreas chapter, missing steps and The Ticket endings.",
                "«Сюжет» показывает, что и где найти: место на карте, нужные предметы и ключи. Добавлены глава «Борей», пропущенные шаги и концовки «Билета».",
            ),
            (
                "Ціна на барахолці — тепер поточна найнижча, як у грі, а не середня за добу. Видно, коли її перевіряли; ціни оновлюються кожні 15 хвилин.",
                "The flea price is now the current lowest offer, as in the game, not the daily average. You can see when it was checked; prices refresh every 15 minutes.",
                "Цена на барахолке — теперь текущая самая низкая, как в игре, а не средняя за сутки. Видно, когда её проверяли; цены обновляются каждые 15 минут.",
            ),
        ],
    },
    Release {
        version: "0.4.22",
        changes: &[
            (
                "Список квестів ближчий до гри: з'явилися квести, для яких уже виконано умову торговця, а 33 вилучені з гри прибрано.",
                "The quest list is closer to the game: quests whose trader condition is already met now appear, and 33 quests removed from the game are gone.",
                "Список квестов ближе к игре: появились квесты, для которых уже выполнено условие торговца, а 33 удалённых из игры убраны.",
            ),
            (
                "Квести за престиж, від'ємну репутацію, видання гри чи розділ Boreas і взаємовиключні більше не показано доступними, а умову написано.",
                "Quests that need prestige, negative reputation, a game edition or the Boreas chapter, and mutually exclusive ones, are no longer shown as available, and the condition is written.",
                "Квесты за престиж, отрицательную репутацию, издание игры или главу Boreas и взаимоисключающие больше не показаны доступными, а условие написано.",
            ),
        ],
    },
    Release {
        version: "0.4.21",
        changes: &[
            (
                "Замість «сюжетний прогрес у грі» видно точну умову: з ким поговорити або скільки квестів торговця ще виконати й які підійдуть.",
                "Instead of “story progress in the game” you see the exact condition: who to talk to, or how many of the trader's quests are left and which ones count.",
                "Вместо «сюжетный прогресс в игре» видно точное условие: с кем поговорить или сколько квестов торговца ещё выполнить и какие подойдут.",
            ),
        ],
    },
    Release {
        version: "0.4.20",
        changes: &[
            (
                "Місце квесту показано на потрібному поверсі: бункери й підвали більше не виглядають як точка на поверхні.",
                "Quest places are shown on the right floor: bunkers and basements no longer look like a point on the surface.",
                "Место квеста показано на нужном этаже: бункеры и подвалы больше не выглядят как точка на поверхности.",
            ),
        ],
    },
    Release {
        version: "0.4.19",
        changes: &[
            (
                "Біля кроків квесту видно місце: ваше збережене фото або шматок мапи з точкою. Клік збільшує.",
                "Quest steps show the place: your saved photo or a piece of the map with the point. Click to enlarge.",
                "Возле шагов квеста видно место: ваше сохранённое фото или кусок карты с точкой. Клик увеличивает.",
            ),
            (
                "Квести й план рейду показано кроками: що зробити, на якій мапі, які предмет і ключ потрібні.",
                "Quests and the raid plan are shown as steps: what to do, on which map, which item and key you need.",
                "Квесты и план рейда показаны шагами: что сделать, на какой карте, какие предмет и ключ нужны.",
            ),
            (
                "Схованка: лічильники «−» і «+» біля предметів, а праворуч спільний список усього, що ще треба. Вкладку «Збір» прибрано.",
                "Hideout: − and + counters next to items, and one list on the right with everything still needed. The Collect tab is gone.",
                "Убежище: счётчики «−» и «+» возле предметов, а справа общий список всего, что ещё нужно. Вкладка «Сбор» убрана.",
            ),
            (
                "У «Босах» і «Квестах» видно, на якій мапі гравці останнім часом бачили Goons.",
                "Bosses and Quests show the map where players last saw the Goons.",
                "В «Боссах» и «Квестах» видно, на какой карте игроки последний раз видели Goons.",
            ),
        ],
    },
    Release {
        version: "0.4.18",
        changes: &[(
            "Виправлено помилку «GitHub тимчасово обмежив запити» під час перевірки оновлень.",
            "Fixed the “GitHub has temporarily limited requests” error when checking for updates.",
            "Исправлена ошибка «GitHub временно ограничил запросы» при проверке обновлений.",
        )],
    },
    Release {
        version: "0.4.17",
        changes: &[
            (
                "Екран рейду: коли починається рейд, програма сама відкриває його мапу з вашими квестами та ключами. Зручно на другому моніторі.",
                "Raid screen: when a raid starts, the app opens its map with your quests and keys. Handy on a second monitor.",
                "Экран рейда: когда начинается рейд, программа сама открывает его карту с вашими квестами и ключами. Удобно на втором мониторе.",
            ),
            (
                "Програма пам'ятає розмір і місце вікна, останню вкладку та фільтри.",
                "The app remembers the window size and position, the last tab and filters.",
                "Программа помнит размер и место окна, последнюю вкладку и фильтры.",
            ),
            (
                "Масштаб інтерфейсу 80–150% у налаштуваннях або клавішами Ctrl і + / −.",
                "Interface scale of 80–150% in the settings or with Ctrl and + / −.",
                "Масштаб интерфейса 80–150% в настройках или клавишами Ctrl и + / −.",
            ),
            (
                "Підказки для першого запуску та це вікно зі змінами після оновлення.",
                "First-run steps, and this window with changes after an update.",
                "Подсказки для первого запуска и это окно с изменениями после обновления.",
            ),
        ],
    },
    Release {
        version: "0.4.16",
        changes: &[(
            "Перевірка оновлень: значок біля версії внизу праворуч і кнопка в налаштуваннях.",
            "Update check: an icon next to the version at the bottom right and a button in the settings.",
            "Проверка обновлений: значок возле версии внизу справа и кнопка в настройках.",
        )],
    },
    Release {
        version: "0.4.15",
        changes: &[
            (
                "«Звірити з грою» у вкладці «Квести»: позначає квести, які ви здали раніше і яких немає в логах гри.",
                "“Check against the game” in the Quests tab: marks quests you completed earlier that are not in the game logs.",
                "«Сверить с игрой» во вкладке «Квесты»: отмечает квесты, которые вы сдали раньше и которых нет в логах игры.",
            ),
            (
                "Дерево квестів: клік по квесту відкриває збоку його опис.",
                "Quest tree: clicking a quest opens its details on the side.",
                "Дерево квестов: клик по квесту открывает сбоку его описание.",
            ),
        ],
    },
];

/// Зміни, яких користувач ще не бачив: новіші за `seen` і не новіші за `current`.
/// Порожній `seen` (версії до появи цього вікна) — лише поточна версія.
pub fn since(seen: &str, current: &str) -> Vec<&'static Release> {
    RELEASES
        .iter()
        .filter(|r| !is_newer(r.version, current))
        .filter(|r| if seen.is_empty() { r.version == current } else { is_newer(r.version, seen) })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_version_is_described() {
        let v = crate::updater::CURRENT;
        assert!(RELEASES.iter().any(|r| r.version == v), "додайте зміни версії {v} у changelog.rs");
        assert!(RELEASES.windows(2).all(|w| is_newer(w[0].version, w[1].version)), "нові версії — зверху");
    }

    #[test]
    fn shows_only_unseen_releases() {
        let v = |seen, cur| since(seen, cur).iter().map(|r| r.version).collect::<Vec<_>>();
        assert_eq!(v("0.4.15", "0.4.17"), ["0.4.17", "0.4.16"]);
        assert_eq!(v("", "0.4.17"), ["0.4.17"]);
        assert_eq!(v("0.4.15", "0.4.16"), ["0.4.16"], "майбутню версію не показуємо");
        assert!(v("0.4.17", "0.4.17").is_empty());
    }
}
