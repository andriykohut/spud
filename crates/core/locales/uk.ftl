# Слова spud українською. Ідентифікатори ті самі, що в en.ftl.
# Форми множини: [one] 1, 21, 31…; [few] 2–4, 22–24…; [many] 0, 5–20, 25–30…; *[other] дроби.
#
# Словник: кожне повідомлення вживає ці слова.
#   folder            папка
#   Recycle Bin       Кошик (Windows), Смітник (macOS і Linux), як в англійській
#   pane              панель
#   tab               вкладка
#   mark / marked     позначити / позначені
#   job               завдання
#   bookmark          закладка
#   drive             диск
#   command palette   палітра команд
#   settings          налаштування
#   quick view        швидкий перегляд
#   item              елемент
#   range             діапазон
#   eject             вилучити
#   mount             змонтувати
#   undo X            скасувати X; що скасовано — віддієслівний іменник: видалення, перейменування
#   archive           архів
#   extract           розпакувати
#   password          пароль
#   temporary copy    тимчасова копія

## Розміри

size-bytes = { $bytes } Б
decimal-separator = ,

## Назви мов, кожна своєю мовою.

language-en = English
language-uk = Українська

## Сторінки налаштувань

page-general = Загальні
page-files = Файли
page-look = Вигляд
page-find = Пошук
page-keys = Клавіші

## Налаштування. `words` — інші слова, за якими їх знаходить пошук.

setting-on = увімк.
setting-off = вимк.
setting-reopen = Відновлювати попередній сеанс
    .words = відновити відкрити сеанс останні папки вікно запуск
setting-keys = Клавіші
    .words = vim lazyvim hjkl розкладка комбінації набір
setting-keys-default = Типові
setting-keys-vim = Vim
setting-check-updates = Перевіряти оновлення
    .words = оновлення версія випуск нова github
setting-menu-bar = Показувати рядок меню
    .words = меню рядок файл правка вигляд перехід
setting-language = Мова
    .words = переклад локаль англійська українська
setting-language-system = Як у системі
setting-show-hidden = Показувати приховані файли
    .words = приховані крапка dotfiles
setting-folders-on-top = Папки вгорі
    .words = каталоги спершу сортування порядок
setting-default-sort = Типове сортування
    .words = порядок стовпець
setting-default-sort-name = Назва А→Я
setting-default-sort-name-reversed = Назва Я→А
setting-default-sort-size = Розмір, спершу більші
setting-default-sort-size-reversed = Розмір, спершу менші
setting-default-sort-modified = Змінено, спершу новіші
setting-default-sort-modified-reversed = Змінено, спершу старіші
setting-tabs = Вкладки
    .words = вкладка смуга кілька папок
setting-font = Шрифт
    .words = гарнітура родина текст назви підписи меню
setting-mono-font = Моноширинний шрифт
    .words = гарнітура родина фіксована ширина код цифри розміри дати
setting-text-size = Розмір тексту
    .words = шрифт масштаб більший менший
setting-scheme = Колірна схема
    .words = колір кольори тема палітра темна світла режим
setting-icons = Значки
    .words = значок іконка тип папка файл
setting-colour-by-kind = Колір назв за типом
    .words = колір кольори тип розширення ls
setting-line-numbers = Номери рядків у перегляді
    .words = рядки номери швидкий перегляд код текст
setting-use-gitignore = Пропускати те, що пропускає .gitignore
    .words = gitignore ігнорувати виключити пропустити пошук знайти

## Колірні схеми. Власні схеми spud перекладено; решта має назви своїх авторів.

scheme-ink = Чорнило
scheme-graphite = Графіт
scheme-jade = Нефрит
scheme-tokyo-night = Tokyo Night
scheme-catppuccin-mocha = Catppuccin Mocha
scheme-rose-pine = Rosé Pine
scheme-kanagawa = Kanagawa
scheme-gruvbox = Gruvbox
scheme-everforest = Everforest
scheme-nord = Nord
scheme-paper = Папір (світла)

## Проблеми з файлом налаштувань. $name — назва налаштування у файлі, як-от files.tabs.

setting-problem-line = рядок { $line }: { $message }
setting-unknown = невідоме налаштування `{ $name }`
setting-not-table = `{ $name }` — не таблиця
setting-is-switch = `{ $name }` — це true або false
setting-is-choice = `{ $name }` — одне з: { $values }
setting-is-number = `{ $name }` — ціле число від { $min } до { $max }
setting-is-font = `{ $name }` — це назва шрифту
setting-font-missing = `{ $name }`: шрифт "{ $font }" не встановлено
setting-skip-list = `{ $name }` — це список шаблонів, як-от ["node_modules", "*.log"]
setting-skip-pattern = `{ $name }`: "{ $pattern }" — не шаблон
setting-is-keys = `{ $name }` — це клавіша або список клавіш, як-от "F2" чи ["F2", "Ctrl+R"]
setting-keys-wrong = `{ $name }`: { $why }
setting-key-none = клавішу не вказано
setting-key-not-modifier = "{ $written }": { $modifier } — не клавіша-модифікатор
setting-key-nothing-after = "{ $written }": після { $modifier } немає клавіші
setting-key-unknown = "{ $written }": { $key } — не клавіша
setting-bookmark-folder = `{ $name }` — це папка, як-от "~/Downloads"
setting-bookmark-not-full = `{ $name }` — не повний шлях

## Екран налаштувань

settings-title = Налаштування
settings-close-hint = Esc закрити
settings-search = Шукати в налаштуваннях
settings-none-match = Нічого не знайдено
settings-no-file = немає місця для файлу налаштувань
settings-open-file = відкрити в редакторі
settings-broken = { $why }. Зміни, зроблені тут, не зберігаються, а виправлений файл їх замінить
settings-skip-note = Що ще пропускати: skip у [find] у файлі налаштувань
settings-fixed = не змінюються
settings-no-key = без клавіші
settings-key-now = тепер у «{ $command }»
settings-keys-hint = { $replace } замінити · { $add } додати · { $reset } типові
settings-press-new-key = натисніть нову клавішу · Esc скасувати
settings-press-key-to-add = натисніть клавішу, яку додати · Esc скасувати
settings-key-fixed-here = { $key } тут не змінити · натисніть іншу
settings-key-taken = { $more ->
    [0] { $key } уже має «{ $command }». Enter забрати · Esc залишити
   *[other] { $key } уже має «{ $command }» (і ще { $more }). Enter забрати · Esc залишити
}

## Команди, як їх називають палітра, меню й сторінка «Клавіші».

cmd-open = Відкрити
cmd-open-with = Відкрити за допомогою…
cmd-quick-preview = Швидкий перегляд
cmd-compare-files = Порівняти файли
cmd-go-to-the-parent-folder = Перейти до батьківської папки
cmd-go-back = Назад
cmd-go-forward = Вперед
cmd-bookmark-this-folder = Додати цю папку в закладки
cmd-go-to-a-bookmark = Перейти до закладки
cmd-go-to-a-drive = Перейти на диск
cmd-find-a-file = Знайти файл
cmd-search-inside-files = Шукати у файлах
cmd-refresh = Оновити
cmd-sort-by-name = Сортувати за назвою
cmd-sort-by-size = Сортувати за розміром
cmd-sort-by-modified = Сортувати за часом зміни
cmd-reverse-sort = Зворотне сортування
cmd-show-or-hide-hidden-files = Показати або сховати приховані файли
cmd-bigger-text = Більший текст
cmd-smaller-text = Менший текст
cmd-default-text-size = Типовий розмір тексту
cmd-go-to-a-folder = Перейти до папки
cmd-copy-to-the-other-pane = Копіювати на іншу панель
cmd-move-to-the-other-pane = Перемістити на іншу панель
cmd-extract = Розпакувати до…
cmd-extract-here = Розпакувати сюди
cmd-pack = Запакувати…
cmd-copy = Копіювати
cmd-cut = Вирізати
cmd-paste = Вставити
cmd-move-copied-items-here = Перемістити скопійоване сюди
cmd-copy-full-paths = Копіювати повні шляхи
cmd-rename = Перейменувати
cmd-new-folder = Нова папка
cmd-delete-permanently = Видалити назавжди
cmd-undo = Скасувати дію
cmd-mark-or-unmark = Позначити або зняти позначку
cmd-mark-all = Позначити все
cmd-invert-marks = Обернути позначки
cmd-clear-marks = Зняти позначки
cmd-mark-and-move-up = Позначити й перейти вгору
cmd-mark-and-move-down = Позначити й перейти вниз
cmd-mark-to-the-top = Позначити до початку
cmd-mark-to-the-bottom = Позначити до кінця
cmd-switch-to-the-other-pane = Перейти на іншу панель
cmd-show-jobs = Показати завдання
cmd-settings = Налаштування
cmd-show-keys = Показати клавіші
cmd-open-the-settings-file = Відкрити файл налаштувань
cmd-check-for-updates = Перевірити оновлення
cmd-quit = Вийти
cmd-new-tab = Нова вкладка
cmd-open-in-a-new-tab = Відкрити в новій вкладці
cmd-close-tab = Закрити вкладку
cmd-next-tab = Наступна вкладка
cmd-previous-tab = Попередня вкладка
cmd-move-tab-left = Перемістити вкладку ліворуч
cmd-move-tab-right = Перемістити вкладку праворуч
cmd-down = Вниз
cmd-up = Вгору
cmd-half-page-down = Пів сторінки вниз
cmd-half-page-up = Пів сторінки вгору
cmd-page-down = Сторінка вниз
cmd-page-up = Сторінка вгору
cmd-first-item = Перший елемент
cmd-last-item = Останній елемент
cmd-visual-mode = Візуальний режим
cmd-mark-or-unmark-and-move-up = Позначити або зняти позначку й перейти вгору
cmd-left-pane = Ліва панель
cmd-right-pane = Права панель
cmd-find-in-this-folder = Знайти в цій папці
cmd-next-match = Наступний збіг
cmd-previous-match = Попередній збіг
cmd-pause-or-resume-the-job = Призупинити або продовжити завдання
cmd-cancel-or-dismiss-the-job = Скасувати або прибрати завдання
cmd-overwrite = Замінити
cmd-overwrite-if-newer = Замінити, якщо новіший
cmd-keep-both = Залишити обидва
cmd-skip = Пропустити
cmd-overwrite-all = Замінити всі
cmd-overwrite-all-if-newer = Замінити всі, якщо новіші
cmd-keep-both-for-all = Залишити обидва для всіх
cmd-skip-all = Пропустити всі
cmd-close-jobs = Закрити завдання
cmd-go-to-tab-1 = Перейти до вкладки 1
cmd-go-to-tab-2 = Перейти до вкладки 2
cmd-go-to-tab-3 = Перейти до вкладки 3
cmd-go-to-tab-4 = Перейти до вкладки 4
cmd-go-to-tab-5 = Перейти до вкладки 5
cmd-go-to-tab-6 = Перейти до вкладки 6
cmd-go-to-tab-7 = Перейти до вкладки 7
cmd-go-to-tab-8 = Перейти до вкладки 8
cmd-go-to-the-last-tab = Перейти до останньої вкладки
cmd-command-palette = Палітра команд
cmd-reveal-in-file-manager = { $os ->
    [macos] Показати у Finder
    [windows] Показати в Провіднику
   *[other] Показати у файловому менеджері
}
cmd-delete = { $os ->
    [windows] Видалити в Кошик
   *[other] Видалити у Смітник
}

## Палітра команд

palette-title = Команди
palette-search = Виконати команду

## Меню. Від menu-about до menu-zoom — лише на Mac.

menu-file = Файл
menu-edit = Правка
menu-view = Вигляд
menu-go = Перехід
menu-jobs = Завдання
menu-window = Вікно
menu-help = Довідка
menu-about = Про spud
menu-settings = Налаштування…
menu-hide = Сховати spud
menu-hide-others = Сховати інші
menu-show-all = Показати всі
menu-quit = Вийти зі spud
menu-minimize = Згорнути
menu-zoom = Масштабувати

## Сторінка «Клавіші»: де працюють команди, і клавіші, які не змінюються.

keys-place-file-list = Список файлів
keys-place-jobs-drawer = Панель завдань
keys-place-bars = Рядки введення
keys-place-preview = Перегляд
keys-place-compare = Порівняння
keys-place-rename-list = Список перейменування
keys-place-settings = Налаштування
keys-move-cursor = Рухати курсор
keys-find-item = Знайти елемент
keys-type-name = введіть назву
keys-mark-mouse = Позначити мишею
keys-modifier-click = { $os ->
    [macos] ⇧клік, ⌘клік
   *[other] Shift+клік, Ctrl+клік
}
keys-open-mouse = Відкрити мишею
keys-double-click = подвійний клік
keys-menu-of-commands = Меню команд
keys-right-click = правий клік
keys-confirm = Підтвердити
keys-cancel = Скасувати
keys-clash-rule = Правило для однакових назв у рядку копіювання
keys-format = Формат у рядку пакування
keys-fill-in = Доповнити папку в рядку шляху
keys-pick-suggested = Вибрати запропоновану папку
keys-close-preview = Закрити перегляд
keys-previous-next-item = Попередній або наступний елемент
keys-rendered-source = Відображення або код
keys-scroll = Прокрутка
keys-top-bottom = На початок або в кінець
keys-close-comparison = Закрити порівняння
keys-next-previous-change = Наступна або попередня зміна
keys-rename-items = Перейменувати елементи
keys-leave-without-renaming = Вийти без перейменування
keys-add-cursor = Додати курсор вище або нижче
keys-find-replace = Знайти або знайти й замінити
keys-previous-next-job = Попереднє або наступне завдання
keys-quit-or-stay = Вийти, поки йдуть завдання, або залишитися
keys-into-list = До списку
keys-change-setting = Змінити налаштування
keys-wait-new-key = Чекати нової клавіші для команди
keys-wait-one-more = Чекати ще однієї клавіші
keys-back-to-default = Повернути типове
keys-previous-next-page = Попередня або наступна сторінка
keys-close-settings = Закрити налаштування

## Спливне вікно клавіш vim: назви груп клавіш після +.

keys-group-find = +знайти
keys-group-search = +пошук
keys-group-tabs = +вкладки
keys-group-panes = +панелі
keys-group-quit = +вихід
keys-group-archive = +архів
keys-group-go-to = +перейти
keys-group-sort = +сортування
keys-group-more = +ще

## Числа: чим відділяються тисячі, як у 41 207.

thousands-separator = { "\u00A0" }

## Панелі

pane-column-name = Назва
pane-column-size = Розмір
pane-column-modified = Змінено
# Як відсортовано стовпець, як це читає екранний диктор після назви стовпця.
pane-sort-a-to-z = від А до Я
pane-sort-z-to-a = від Я до А
pane-sort-smallest-first = спершу менші
pane-sort-largest-first = спершу більші
pane-sort-oldest-first = спершу старіші
pane-sort-newest-first = спершу новіші
pane-empty-folder = Порожня папка
# Що екранний диктор каже про елемент. Якщо підходить кілька, він називає всі по черзі, як-от
# «photos (папка) (позначено)».
pane-folder = { $name } (папка)
pane-hidden = { $name } (приховано)
pane-marked-item = { $name } (позначено)
pane-cut = { $name } (вирізано)
# Як повідомлення називають кілька елементів разом (називний і знахідний відмінки).
pane-items = { $count ->
    [one] { $count } елемент
    [few] { $count } елементи
   *[other] { $count } елементів
}
# Рядок стану; $size — загальний розмір файлів.
pane-in-range = { $count } у діапазоні · { $size }
pane-listed = { $count ->
    [one] { $count } елемент
    [few] { $count } елементи
   *[other] { $count } елементів
} · { $size }
pane-marked = { $count } позначено · { $size }
# Рядок стану, коли розмір якогось файлу невідомий, як-от всередині окремого .gz або .bz2.
pane-in-range-no-size = { $count } у діапазоні
pane-marked-no-size = { $count } позначено
# Рядок стану всередині архіву: $count — те, що рядок стану каже інакше, $name — назва файлу
# архіву, як-от photos.zip.
pane-in-archive = { $count } · всередині { $name }, лише для читання
# Поки файли перетягують над папкою.
pane-drop-already-in = Уже в { $name }
# $what — назва файлу або скільки елементів, як каже pane-items.
pane-drop-copy = Копіювати { $what } до { $name }
# Елементи всередині архіву, перетягнуті з нього; $what — як у pane-drop-copy.
pane-drop-extract = Розпакувати { $what } до { $name }
pane-free = вільно { $size }
pane-no-such-folder = такої папки немає
# Рядок копіювання, переміщення й розпакування: підпис перед введеною папкою, далі що робити, коли
# назва вже зайнята.
pane-copy-to = Копіювати { $what } до
pane-move-to = Перемістити { $what } до
pane-extract-to = Розпакувати { $what } до
pane-on-clash = при збігу:
pane-clash-ask = питати
pane-clash-skip = пропускати
pane-clash-overwrite = замінювати
pane-clash-overwrite-older = замінювати старіші
pane-clash-keep-both = залишати обидва
# Рядок пакування: напис перед шляхом архіву, який вводять, далі формат за закінченням назви.
pane-pack-into = Запакувати { $what } у
pane-format = формат:
pane-find = пошук: { $text }
# Показана вкладка, як її читає екранний диктор.
pane-tab-shown = { $name } (поточна)
# Під рядком шляху: скільки ще папок підходить до введеного шляху.
pane-more = ще { $count }

## Повідомлення в рядку стану

note-drag-failed = Не вдалося перетягнути: { $error }
note-folder-removed = Папку { $name } видалено
# $name — назва файлу архіву, як-от photos.zip.
note-archive-removed = Архів { $name } видалено
note-skipped-gone = Пропущено { $name }: цієї папки вже немає
note-skipped-gone-many = { $count ->
    [one] Пропущено { $count } папку, якої вже немає
    [few] Пропущено { $count } папки, яких уже немає
   *[other] Пропущено { $count } папок, яких уже немає
}
note-not-there = { $path } не знайдено
note-not-there-anymore = { $path } уже немає
note-hidden = { $name } приховано
note-already-bookmarked = Уже є в закладках як { $name }
# $file — назва файлу налаштувань.
note-bookmarked-not-saved = Додано закладку { $name } (не збережено: у { $file } є помилка)
note-bookmarked-key = Додано закладку { $name } · { $key } показує закладки
note-bookmarked = Додано закладку { $name }
note-no-app-opened = Жодна програма не відкрила { $name }
# $name — назва файлу архіву, як-от photos.zip.
note-opened-copy = Відкрито тимчасову копію; зміни не потраплять назад у { $name }
# $name — назва файлу.
note-extracting = Розпаковування { $name }...
note-extracting-many = Розпаковування { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
}...
note-deleting = Видалення { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
}...
note-renaming = Перейменування...
note-renaming-many = Перейменування { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
}...
# $why — чому не вдалося з першим.
note-rename-failed = Не вдалося перейменувати { $failed } з { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
}: { $why }
note-creating-folder = Створення папки...

## Що зроблено, як це називає скасування: «Скасовано видалення a.txt».

done-delete = видалення { $name }
done-delete-many = видалення { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
}
done-rename = перейменування { $from } на { $to }
done-rename-many = перейменування { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
}
done-new-folder = створення папки { $name }

## Запити. Рядок клавіш — підказки: клавіша, пробіл, далі що вона робить.

ask-delete-permanently = Видалити { $what } назавжди? Повернути { $os ->
    [windows] з Кошика
   *[other] зі Смітника
} не вийде.
ask-delete-permanently-keys = Enter видалити · Esc скасувати
ask-no-bin = { $what } не можна покласти { $os ->
    [windows] в Кошик
   *[other] у Смітник
}. Видалити назавжди?
ask-no-bin-keys = Enter видалити · Esc залишити

## Пошук за назвою в панелі, рядок / у vim: на котрому збігу курсор.

find-line-at = { $at } з { $count }
find-line-no-match = немає збігів

## Список перейменування

rename-title = Перейменувати { $count ->
    [one] { $count } елемент
    [few] { $count } елементи
   *[other] { $count } елементів
} у { $folder }
rename-changes = змінено { $changed } з { $count }
rename-keys = { $os ->
    [macos] ⏎ перейменувати · Esc скасувати
   *[other] Enter перейменувати · Esc скасувати
}
rename-new-names = Нові назви
rename-esc-again = Ще раз Esc — і нові назви буде відкинуто
rename-problem = рядок { $line }: { $problem }
# Стара назва в рядку курсора.
rename-was = було { $name }

## Підказки клавіш, спільні для вибору: клавіша, пробіл, далі що вона робить.

hint-go = { $os ->
    [macos] ⏎ перейти
   *[other] Enter перейти
}
hint-new-tab = { $os ->
    [macos] ⌘⏎ нова вкладка
   *[other] Ctrl+Enter нова вкладка
}
hint-remove = { $os ->
    [macos] ⌦ прибрати
   *[other] Del прибрати
}

## Закладки. $side — панель, ліва чи права.

bookmark-title = Закладки
bookmark-search = Перейти до закладки в { $side ->
    [left] лівій
   *[right] правій
} панелі
# Закладка, папки якої вже немає.
bookmark-missing = відсутня
bookmark-row-missing = { $name } { $path } відсутня
bookmark-none = Закладок ще немає
bookmark-none-key = Закладок ще немає · { $key } додає поточну папку до закладок

## Диски. $side — панель, ліва чи права.

drive-title = Диски
drive-search = Перейти до диска в { $side ->
    [left] лівій
   *[right] правій
} панелі
drive-hint-eject = { $os ->
    [macos] ⌘E вилучити
   *[other] Ctrl+E вилучити
}
# Назви кількох дисків: «A (E:), B (F:) і C (G:)».
drive-names = { $first } і { $last }
drive-space = вільно { $free } з { $total }
drive-offline = недоступний
drive-not-mounted = не змонтовано
drive-no-disc = немає диска
drive-ejecting = вилучення…
drive-tag-external = зовнішній
drive-tag-network = мережевий
drive-tag-disc = оптичний
# Чому диск не вдалося вилучити чи змонтувати; «він» — це диск.
drive-failed = не вдалося
drive-file-open = якась програма має відкритий на ньому файл
drive-veto-program = його використовує { $name }
drive-veto-service = його використовує служба { $name }
drive-veto-in-use = щось досі його використовує
drive-veto-admin = потрібні права адміністратора
drive-veto-other = Windows відмовила (вето { $kind })
drive-refused = Windows відмовила (помилка { $code })
drive-no-letter = у нього немає літери диска
drive-no-device = spud не може визначити, на якому він пристрої
drive-not-mounted-reason = його не змонтовано
drive-mounted-unseen = його змонтовано туди, де spud його не бачить
drive-tool-missing = { $tool } не встановлено
drive-no-path = macOS не може прочитати його шлях

## Пошук файлу

find-in = Пошук у { $folder }
find-keys = { $os ->
    [macos] ⏎ перейти · ⌘⏎ показати в панелі · ⌘I усі файли
   *[other] Enter перейти · Ctrl+Enter показати в панелі · Ctrl+I усі файли
}
find-nothing = Тут нічого шукати
find-matched = { $matched } з { $found }
# $shown — $count із відділеними тисячами.
find-files = { $count ->
    [one] { $shown } файл
    [few] { $shown } файли
   *[other] { $shown } файлів
}
find-looking = шукаю…
find-all-files = усі файли

## Пошук у файлах

search-in = Шукати в { $folder }
# Видно в порожньому полі для файлів; шаблони — приклад.
search-files = Файли, як-от *.log, !old*
search-keys = { $os ->
    [macos] ⏎ перейти · ⇥ які файли · ⌘R регулярний вираз · ⌘I усі файли · F5 ще раз
   *[other] Enter перейти · Tab які файли · Ctrl+R регулярний вираз · Ctrl+I усі файли · F5 ще раз
}
# $shown — $count із відділеними тисячами. $files — search-in-files нижче.
search-lines = { $count ->
    [one] { $shown } рядок у { $files }
    [few] { $shown } рядки у { $files }
   *[other] { $shown } рядків у { $files }
}
search-in-files = { $count ->
    [one] { $count } файлі
   *[other] { $count } файлах
}
search-most = перші { $count } рядків
search-none = немає збігів
search-stopped = зупинено
# Файли, які OneDrive чи iCloud тримає в мережі: щоб прочитати, їх довелося б завантажити.
search-online-only = { $count } лише в мережі
search-regex = регулярний вираз
# $why — що не так із регулярним виразом, завжди англійською.
search-wrong-text = не регулярний вираз: { $why }
search-wrong-files = "{ $pattern }" — не шаблон файлів

## Відкрити за допомогою

open-with-title = Відкрити за допомогою
# $what — назва файлу або скільки елементів, як каже pane-items.
open-with-search = Чим відкрити { $what }
open-with-default = типова
open-with-other = Інша програма…
open-with-looking = Пошук програм
open-with-gone = Ця програма більше не відкриває такі файли
open-with-unreadable = Не вдається прочитати desktop-файл цієї програми

## Ще повідомлення в рядку стану

note-checking-updates = Перевірка оновлень...
note-update-out = Вийшов spud { $version }
note-update-latest = spud { $version } — найновіша версія
# $reason — одна з причин update- нижче.
note-update-failed = Не вдалося перевірити оновлення: { $reason }
note-compare-pick = Позначте два файли для порівняння або поставте курсор кожної панелі на один
note-compare-in-archive = Спершу розпакуйте їх, щоб порівняти
note-search-in-archive = Спершу розпакуйте файли, щоб шукати в них
# $name — назва файлу архіву, як-от photos.zip.
note-archive-read-only = { $name } не можна змінити; спершу розпакуйте
# $name — назва файлу.
note-not-an-archive = { $name } не є архівом, який spud уміє відкрити
note-settings-file-failed = Не вдалося створити файл налаштувань: { $error }
note-clipboard-failed = Не вдалося скористатися буфером обміну: { $error }
# $what — назва файлу або скільки елементів, як каже pane-items; $count — скільки елементів.
note-cut = Вирізано { $what }
note-cut-key = Вирізано { $what } · { $paste } в іншій папці перемістить { $count ->
    [1] його
   *[other] їх
} туди
note-copied = Скопійовано { $what }
note-copied-to = Скопійовано { $what } до { $to }
note-copied-to-undo = Скопійовано { $what } до { $to } · { $key } скасовує
note-extracted-to = Розпаковано { $what } до { $to }
note-extracted-to-undo = Розпаковано { $what } до { $to } · { $key } скасовує
note-nothing-to-paste = Нічого вставити: у буфері обміну немає файлів
note-copied-path = Скопійовано шлях: { $what }
note-copied-paths = Скопійовано шляхів: { $count }
note-open-with-failed = Не вдалося відкрити цією програмою: { $error }
# $names — назви дисків, як їх поєднує drive-names; $reason — одна з причин drive-.
note-connect-failed = Не вдалося підключити { $names }: { $reason }
note-mount-failed = Не вдалося змонтувати { $names }: { $reason }
note-no-disc = У { $title } немає диска
note-cant-eject = { $names } не можна вилучити
note-not-connected = { $names } не підключено
# $drives — скільки дисків у $names; $jobs — скільки завдань їх використовують.
note-drive-in-use = { $names } { $drives ->
    [one] використовується
   *[other] використовуються
} { $jobs ->
    [one] { $jobs } завданням
   *[other] { $jobs } завданнями
}
note-drive-in-use-key = { $names } { $drives ->
    [one] використовується
   *[other] використовуються
} { $jobs ->
    [one] { $jobs } завданням
   *[other] { $jobs } завданнями
} ({ $key })
note-ejected = Вилучено { $names }
note-eject-failed = Не вдалося вилучити { $names }: { $reason }
note-nothing-to-undo = Нічого скасовувати
note-undo-still-running = Остання дія ще триває
note-cant-undo-permanent = Видалення назавжди не можна скасувати
# $what — одна з фраз done-.
note-undid = Скасовано { $what }
note-stopped-undoing = Зупинено скасування: { $what }
# $said — note-undid або note-stopped-undoing; $names — до трьох назв елементів.
note-undo-left = { $said } · змінено відтоді й не зачеплено: { $count } — { $names }
# $reason — чому, як-от delete-still-there або слова самої системи.
note-delete-failed = Не вдалося видалити { $count ->
    [one] { $count } елемент
    [few] { $count } елементи
   *[other] { $count } елементів
}: { $reason }
delete-still-there = файли досі на місці

## Ще про зроблене, як це називає скасування.

done-copy = копіювання { $name } до { $to }
done-copy-many = копіювання { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
} до { $to }
done-move = переміщення { $name } до { $to }
done-move-many = переміщення { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
} до { $to }
done-extract = розпакування { $name } до { $to }
done-extract-many = розпакування { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
} до { $to }
done-pack = пакування { $name } у { $to }
done-pack-many = пакування { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
} у { $to }

## Кнопка вікна вибору файлу для «Інша програма» у «Відкрити за допомогою».

open-with-choose = Відкрити

## Завдання

jobs-title = Завдання
jobs-none = Завдань немає
# Дія перед елементами завдання в його рядку.
job-copy = копіювання
job-move = переміщення
job-extract = розпакування
job-pack = пакування
job-undo = скасування
# Родовий відмінок: «копіювання 3 елементів».
job-items = { $count ->
    [one] { $count } елемента
   *[other] { $count } елементів
}
# Розмір папки в списку збігів.
job-folder = папка
# Завдання, як його читає екранний диктор: «копіювання 3 елементів до D:\backup: 42%».
job-described = { $verb } { $what } до { $to }: { $status }
# Пакування, як його читає екранний диктор: «пакування 3 елементів у D:\backup\photos.zip: готово».
job-described-into = { $verb } { $what } у { $to }: { $status }
job-done = готово
job-paused = призупинено
job-waiting = чекає на диск
job-cancelling = скасування...
job-paused-at = призупинено · { $percent }%
# $speed — розмір за секунду; $left — скільки лишилося, як 1:05.
job-progress = { $percent }% · { $speed }/с · { $left }
jobs-speed = { $speed }/с
# Підсумок унизу вікна.
jobs-running = ⇅ { $count ->
    [one] { $count } завдання
    [few] { $count } завдання
   *[other] { $count } завдань
}
jobs-left = лишилося { $time }
jobs-conflicts = ! { $count ->
    [one] { $count } збіг
    [few] { $count } збіги
   *[other] { $count } збігів
}
jobs-with-problems = ! з проблемами: { $count }
jobs-finished-with-problems = ! завершено з проблемами: { $count }
jobs-quit = { $count ->
    [1] { $count } завдання ще триває. Вийти й скасувати його?
    [one] { $count } завдання ще триває. Вийти й скасувати їх?
    [few] { $count } завдання ще тривають. Вийти й скасувати їх?
   *[other] { $count } завдань ще тривають. Вийти й скасувати їх?
}   Enter вийти · Esc лишитися
jobs-closing = Скасування завдань перед закриттям...
# Підказки клавіш унизу: що робить кожна клавіша.
jobs-hint-preview = перегляд
jobs-hint-copy = копіювати
jobs-hint-move = перемістити
jobs-hint-commands = команди
jobs-hint-keys = клавіші
# Підказки: клавіша, пробіл, далі що вона робить; з клавішами vim «залишити обидва» — це b.
jobs-conflict-keys = o замінити · u замінити старіший · k залишити обидва · s пропустити · Shift+клавіша для всіх
jobs-conflict-keys-vim = o замінити · u замінити старіший · b залишити обидва · s пропустити · Shift+клавіша для всіх
# Збіг, як його читає екранний диктор: розмір і дата кожного боку.
jobs-conflict = { $name }: новий { $new_size } { $new_date }, наявний { $old_size } { $old_date }
jobs-conflict-new = новий
jobs-conflict-existing = наявний
jobs-no-bin = { $os ->
    [windows] немає Кошика
   *[other] немає Смітника
}: o видаляє старий назавжди

## Звіт завдання

report-conflicts = { $count ->
    [one] { $count } збіг
    [few] { $count } збіги
   *[other] { $count } збігів
}
# $name — перший елемент, з яким не вдалося; $reason — чому.
report-failed = не вдалося: { $count }, { $name }: { $reason }
# $what — одне з повідомлень transfer-lost-.
report-detail-lost = { $name } скопійовано, але { $what }
report-details-lost = скопійовано не з усім: { $count }, { $name }: { $what }

## Копіювання й переміщення

transfer-type-name = Введіть назву
transfer-already-there = Він уже там; введіть нову назву
transfer-already-there-many = Вони вже в цій папці
transfer-into-itself = Не можна покласти папку в неї саму
transfer-will-create = Буде створено { $folder }
transfer-cant-delete-old = не вдається видалити старий: { $error }
transfer-cant-bin-old = не вдається покласти старий { $os ->
    [windows] в Кошик
   *[other] у Смітник
}: { $error }
transfer-new-one-at = { $error }; новий лежить у { $path }
transfer-size-differs = копія вийшла іншого розміру
transfer-lost-xattrs = розширені атрибути не збережено
transfer-lost-acl = список доступу не збережено
transfer-lost-permissions = дозволи не збережено
transfer-lost-dates = дати не збережено

## Розпакування

extract-link-outside = воно посилається за межі папки, тож його не створено
extract-link-windows = у Windows посилання не створюються
extract-hard-link-missing = те, на що воно посилається, не розпаковано разом із ним
extract-unsafe-names = { $count ->
    [one] { $count } елемент із небезпечною назвою пропущено
    [few] { $count } елементи з небезпечними назвами пропущено
   *[other] { $count } елементів із небезпечними назвами пропущено
}

## Пакування

# Чому посилання на папку пропущено в 7z, який зберігає те, на що посилання вказують.
pack-link-loop = воно посилається на папку, у якій саме лежить
# Чому рядок пакування не приймає введену назву: її закінчення не позначає жодного з його форматів.
pack-pick-format = Виберіть zip, tar.gz, tar.zst або 7z (Tab)

## Назви, які не можна вжити

name-empty = Назва порожня
name-exists = «{ $name }» уже існує
name-reserved = «{ $name }» зарезервовано
# $char — символ у лапках, як '*'.
name-cant-contain = Не може містити { $char }
name-cant-end = Не може закінчуватися пробілом чи крапкою
name-reserved-windows = «{ $name }» зарезервовано Windows

## Проблеми списку перейменування

bulk-names-for-items = { $count ->
    [one] { $count } назва
    [few] { $count } назви
   *[other] { $count } назв
} для { $items ->
    [one] { $items } елемента
   *[other] { $items } елементів
}
bulk-whole-only = Цю назву можна змінити лише окремо
bulk-twice = «{ $name }» тут двічі
# $why — чому перейменування не вдалося; $path — елемент, який не вдалося повернути.
bulk-one-is-now = { $why }; один тепер { $path }: { $error }

## Причини від Кошика

bin-windows-skipped = Windows його пропустила
bin-windows-error = помилка Windows { $code }
bin-still-there = він досі на місці
bin-not-full-path = це не повний шлях

## Швидкий перегляд

# Вміст папки, коли полічено.
viewer-contents = { $count ->
    [one] { $count } елемент
    [few] { $count } елементи
   *[other] { $count } елементів
}, { $size }
viewer-lines = { $count ->
    [one] { $count } рядок
    [few] { $count } рядки
   *[other] { $count } рядків
}
viewer-first-lines = перші { $count ->
    [one] { $count } рядок
    [few] { $count } рядки
   *[other] { $count } рядків
}
# Що показує файл Markdown, далі що покаже Tab; « · Tab » лишіть як є.
viewer-rendered = відтворено · Tab код
viewer-source = код · Tab відтворено
viewer-picture = зображення
viewer-text-of = Текст { $name }
# Підказки: клавіша, пробіл, далі що вона робить.
viewer-keys = ←→ елементи · Esc закрити
viewer-keys-tab = Tab { $to } · ←→ елементи · Esc закрити
viewer-counting = Підрахунок...
viewer-no-preview = Для такого файлу перегляду немає
viewer-extract-first = Спершу розпакуйте його, щоб переглянути
viewer-name = Назва
viewer-kind = Тип
viewer-size = Розмір
viewer-modified = Змінено
viewer-created = Створено
viewer-permissions = Дозволи
viewer-link = Посилання
viewer-folder = Папка
viewer-file = Файл
viewer-read-only = лише читання
viewer-read-write = читання й запис

## Порівняння файлів

compare-comparing = Порівняння…
compare-identical = Файли однакові
compare-line-endings = Текст той самий; різняться лише кінці рядків
compare-differ-at = Файли різняться, починаючи з позиції { $offset }
compare-failed = Не вдалося порівняти: { $error }
# Підказки: клавіша, пробіл, далі що вона робить.
compare-keys = { $next } наступна зміна · { $previous } попередня · Esc закрити

## Оновлення

update-notice = Вийшов spud { $version }, відкрити сторінку випуску
# Після «spud» і версії, унизу вікна.
update-is-out = вийшов
update-hide = Сховати повідомлення про оновлення
update-timed-out = час очікування минув
update-answered = GitHub відповів { $code }
update-unreachable = не вдалося з’єднатися з GitHub
update-no-way = немає способу з’єднатися з GitHub
update-unreadable = не вдалося прочитати найновішу версію

## Вибір шрифту

font-search-mono = Шрифт для розмірів, дат, клавіш і коду
font-search-ui = Шрифт для назв, підписів і меню
font-default = типовий
font-looking = Пошук шрифтів…
font-none-match = Жоден шрифт не підходить
font-keys = { $os ->
    [macos] ⏎ вибрати · Esc скасувати
   *[other] Enter вибрати · Esc скасувати
}

## Ще проблеми: з файлом налаштувань і буфером обміну

# $name — назва команди у файлі налаштувань, як-от keys.copy_to.
setting-not-command = `{ $name }` — не команда
settings-os-no-place = система не має місця для налаштувань
clipboard-not-unicode = { $path } — некоректний Unicode
clipboard-cant-cut = не вдається позначити файли як вирізані

## Що пішло не так, словами spud, для найчастіших помилок системи. Решта — так, як їх
## називає система.

error-not-found = його немає
error-access-denied = доступ заборонено
error-disk-full = диск заповнено
error-already-exists = щось із такою назвою вже є
error-read-only = диск лише для читання
error-in-use = його використовує інша програма
# $name — назва файлу архіву, як-от photos.zip.
archive-needs-password = Для { $name } потрібен пароль
archive-wrong-password = Це не той пароль
# $reason — чому програма читання архіву його не прийняла: одна з причин archive- нижче
# або її власні слова.
archive-unreadable = Не вдалося прочитати { $name }: { $reason }
archive-not-7z = це не архів 7z
# $method — назва способу, яким його стиснуто, як-от BROTLI.
archive-method = його стиснуто способом { $method }, який spud не вміє розпаковувати
archive-cut-short = він обривається передчасно

## Що значок рядка каже програмі читання з екрана.
kind-folder = папка
kind-code = код
kind-document = документ
kind-picture = зображення
kind-video = відео
kind-audio = аудіо
kind-archive = архів
kind-file = файл

## Лише для тестів i18n.

test-files = { $count ->
    [one] { $count } файл
    [few] { $count } файли
    [many] { $count } файлів
   *[other] { $count } файлу
}
test-named = Назва { $name }
test-os = { $os ->
    [windows] windows
    [macos] macos
   *[other] linux
}
