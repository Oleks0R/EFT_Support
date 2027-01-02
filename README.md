<div align="center">

<img src="docs/icon.png" width="112" alt="Іконка EFT Помічник">

# EFT Помічник

**Квести, мапи, ціни й план рейду для Escape from Tarkov в одному вікні**

### [⬇ Завантажити для Windows](https://github.com/Oleks0R/EFT_Support/releases/latest/download/eft_helper.exe)

Безкоштовно · Українська, English, Русский · PvP, PvE і сезон

[Можливості](#можливості) · [Встановлення](#встановлення) · [Безпека](#чи-це-безпечно) · [English](#english)

<img src="docs/screenshots/raid.png" alt="План рейду: квести лише цієї локації та квести на різних локаціях">

</div>

## Можливості

### Перед рейдом
- **План рейду:** на яку локацію краще йти, що взяти з собою і яких ключів бракує.
- **Мапи:** виходи з умовами, спавни, замкнені двері, лут і точки ваших квестів.
- **Боси та ключі:** де шукати босів і Goons, які ключі беруть для заробітку.
- **Набої та броня:** порівняння характеристик і найдешевша ціна.

### Прогрес
- **Квести:** прийняті й виконані позначаються самі за логами гри. Є кроки з місцем на мапі, дерево квестів і шлях до Каппи.
- **Сюжет:** що зробити й де це знайти.
- **Схованка:** рівні модулів і спільний список того, що ще треба зібрати.
- **Профіль:** точний рівень, навички, досягнення та спорядження з файлу tarkov.dev.
- **Статистика:** ваші рейди за днями.

### Гроші
- **Ціни:** барахолка, торговці, графіки. Вікно цін відкривається поверх гри клавішами `Ctrl+Shift+F`.
- **Торгівля, крафт і бартер:** прибуток з урахуванням комісії.
- **Коло сектантів:** рецепти з відомим результатом і найдешевші набори на 400 000 ₽.

### Довідка
- **Вікі:** пошук і статті Escape from Tarkov Wiki прямо в застосунку, із закладками й читанням без інтернету.

### З друзями
- **Загін:** спільні квести через [TarkovTracker](https://tarkovtracker.org).

## Знімки

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/maps.png" alt="Мапа Таможні з виходами"><br><b>Мапи</b>: виходи, переходи та квести</td>
    <td width="50%"><img src="docs/screenshots/quests.png" alt="Список квестів і опис"><br><b>Квести</b>: кроки, нагороди, шлях до Каппи</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/prices.png" alt="Ціни на барахолці"><br><b>Ціни</b>: де продати й для чого потрібно</td>
    <td><img src="docs/screenshots/hideout.png" alt="Модулі схованки"><br><b>Схованка</b>: що ще треба зібрати</td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/screenshots/circle.png" alt="Рецепти Кола сектантів"><br><b>Коло сектантів</b>: що покласти й що отримаєте</td>
  </tr>
</table>

## Встановлення

1. [Завантажте `eft_helper.exe`](https://github.com/Oleks0R/EFT_Support/releases/latest/download/eft_helper.exe) і запустіть.
2. Оберіть мову та папку. Права адміністратора не потрібні.
3. У «Налаштуваннях» увімкніть «Синхронізувати квести з гри».
4. Якщо частину квестів ви здали раніше, відкрийте «Квести» → «Звірити з грою».

> [!NOTE]
> Windows може показати попередження SmartScreen, бо файл не має платного цифрового підпису. Натисніть «Докладніше» → «Однаково запустити».

Про нову версію програма повідомить сама.

## Чи це безпечно?

- **Гру не чіпає.** Програма не читає пам'ять гри й не змінює її файлів, лише читає логи, які гра сама записує на диск.
- **Прогрес у вас.** Він зберігається на вашому комп'ютері в папці `eft_data`. Якщо підключити TarkovTracker, квести синхронізуються і з ним.
- **Код можна переглянути.** Файл для завантаження збирає GitHub Actions із коду цього репозиторію.

## Збірка з коду

Потрібен [Rust](https://rustup.rs):

```powershell
cargo run --release
```

## English

**EFT Helper** is a free Windows companion for Escape from Tarkov, available in English, Ukrainian and Russian.

- Quests are tracked automatically from the game logs, with steps shown on the map.
- The raid plan shows where to go, what to bring and which keys you are missing.
- Escape from Tarkov Wiki articles right in the app, with search, bookmarks and offline reading.
- Maps, flea market prices, crafts, Cultist Circle recipes, hideout, ammo and armor.
- It does not read game memory or change game files.

[**Download for Windows**](https://github.com/Oleks0R/EFT_Support/releases/latest/download/eft_helper.exe), run the file and choose your language.

## Джерела

- Дані й мапи: [tarkov.dev](https://tarkov.dev), [tarkov-data-overlay](https://github.com/Wilsman/tarkov-data-overlay)
- Статті вікі, умови виходів, підказки місць, рецепти Кола: [Escape from Tarkov Wiki](https://escapefromtarkov.fandom.com) ([CC BY-NC-SA](https://creativecommons.org/licenses/by-nc-sa/3.0/))
- Лут за ключами: [raidsignal.com](https://raidsignal.com)
- Фото місць, якщо їх увімкнути: [eft.su](https://eft.su)

<sub>Фанатський проєкт, не пов'язаний з Battlestate Games. Escape from Tarkov та зображення з гри належать їхнім власникам.</sub>
