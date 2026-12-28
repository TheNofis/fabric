# Fabric shell

Десктоп-шелл для driftwm и Hyprland на Rust (`iced`, layer-shell): бар, центр управления, лаунчер, календарь,
заметки Dayline, сообщения iPhone, плеер, системный монитор, лимиты Claude, уведомления, голосовой ввод,
диалоги пароля и часы на обоях.

Прежняя версия на Python и GTK лежит в ветке [`python`](https://github.com/TheNofis/fabric/tree/python).

## Установка

Нужны Rust, шрифты Inter и JetBrainsMono Nerd Font (обычный `Inter`, не вариативный), `pipewire` (`wpctl`, `pactl`),
NetworkManager, `foot`, `chromium`, `copyq`, `wl-clipboard`, `wtype` и `uv` для голосового ввода.

```sh
git clone https://github.com/TheNofis/fabric ~/.config/fabric
cd ~/.config/fabric/rust
cargo build --release
target/release/fabric-shell run          # run --mock: на выдуманных данных
```

В Hyprland шелл запускает и перезапускает `launch.sh`. Размытие под панелями рисует композитор: включите его
для слоёв `fabric-.*`, кроме `fabric-desktop-clock.*`.

Для синхронизации Dayline с iCloud нужен Python с `pyicloud`, без него заметки остаются локальными:

```sh
python -m venv ~/.config/fabric/.venv
~/.config/fabric/.venv/bin/pip install -r ~/.config/fabric/requirements.txt
```

## Настройка

`~/.config/fabric-shell/config.toml`: главный монитор, акцент, прозрачность, шрифт. Файл не обязателен, все ключи со значениями
по умолчанию есть в [`rust/config.example.toml`](rust/config.example.toml). `fabric-shell check` проверяет его.

## Команды

| Команда | Что делает |
|---|---|
| `action.sh <действие>` | для горячих клавиш: `toggle-launcher`, `toggle-control`, `toggle-notifications`, `toggle-calendar`, `toggle-dayline`, `toggle-messages`, `toggle-voice`, `toggle-music`, `toggle-sysmon`, `show-volume-osd`, `brightness-up`, `brightness-down` |
| `askpass.sh` | `SSH_ASKPASS`: пароли `ssh`, `ssh-add` и `git` спрашивает диалог шелла |
| `fabric-shell mcp` | Dayline для ИИ-клиентов: `claude mcp add -s user dayline -- ~/.config/fabric/rust/target/release/fabric-shell mcp` |

## Лаунчер

| Ввод | Результат |
|---|---|
| `chr`, `cs2`, `lw`, `chrmium` | приложения: префикс, подстрока, затем нечёткий поиск; чаще запускаемые выше |
| `gh`, `sj24` | сайты из [`sites.toml`](sites.toml), открываются в браузере |
| `ssh` | SSH-хосты из `sites.toml`, открываются в терминале |
| `youtube.com`, `https://…` | открыть ссылку |
| `(1+2)*3^2`, `sqrt(2)` | калькулятор, `Enter` копирует результат |
| `lock`, `suspend`, `reboot`, `shutdown`, `logout` | кроме блокировки, каждое действие требует повторного нажатия Enter или клика |
| `> htop` | команда в терминале (`foot`) или в фоне |
| `pw`, `password`, `пароль` | `Enter` создаёт случайный пароль из 32 символов и копирует его в буфер обмена |
| `c:` `c: текст` | история CopyQ |
| `:fire` | эмодзи, `Enter` копирует |
| что угодно без совпадений | поиск в Chromium |

`↑`/`↓`, `Tab`/`Shift+Tab` — выбор, `Enter` или клик — запуск, `Esc` или клик мимо — закрыть.

### Сайты и SSH

```toml
[GitHub]
url = "https://github.com"

["Build server"]
ssh = "dev@build.example"
```

Файл перечитывается при каждом открытии лаунчера, перезапуск не нужен.

## Устройство

Код в [`rust/`](rust), устройство описано в [`rust/ARCHITECTURE.md`](rust/ARCHITECTURE.md), вид и правила интерфейса в
[`rust/DESIGN.md`](rust/DESIGN.md). Тесты: `cargo test --workspace` в `rust/`. В `scripts/` лежат помощники, которые шелл запускает сам:
iCloud, голос, точка доступа iPhone.

## Палитра Graphite

[Локальные профили](themes/graphite/README.md) меняют плотность фона терминала, переписки и Discord. Цвета самого шелла
задаёт `config.toml`, не они.

## Тема Discord

Для **Discord Phoenix с Sunbird** установите [Fabric Graphite](themes/discord/phoenix/fabric.theme.css) в каталог тем и выберите её в Sunbird. Из корня проекта в Linux выполните

```sh
install -Dm644 themes/discord/phoenix/fabric.theme.css ~/.local/share/discord-phoenix/sunbird/themes/fabric.theme.css
```

Для обновления повторите команду. Sunbird подхватывает изменения активной темы без перезапуска. Внешние симлинки он не читает.

В `~/.config/hypr/conf/rules.lua` для `com.discord.libdiscord` включено размытие. В смешанном профиле непрозрачность окна составляет 87% в фокусе и в фоне, 100% в полноэкранном режиме. Phoenix смешивает с обоями всё окно, включая подписи и аватары. Поэтому в теме светлые подписи и отдельный графитовый фон для списка чатов.

Для **Vesktop с Vencord** используйте [версию с горизонтальным списком серверов](themes/discord/fabric.theme.css). Включите прозрачность окна в Vencord. Эта версия задаёт прозрачность фона в CSS.

## Тема Telegram и AyuGram

Скрипт `themes/telegram/build.sh` собирает `themes/telegram/fabric.tdesktop-theme`. В разделе «Настройки чатов» откройте «Фон чата», нажмите «Выбрать из файла» и выберите собранную тему. В английском интерфейсе это **Chat wallpaper → Choose from file → Keep changes**.

В Hyprland локальная сборка AyuGram по умолчанию использует для фона переписки `#636366` с непрозрачностью 16%. В смешанном профиле фон переписки имеет оттенок `#292630` и непрозрачность 24%. Фон сообщений и поля ввода остаётся плотным. Текст, фотографии и аватары сохраняют полную непрозрачность. Собственные обои чатов и выбранный вручную шрифт сохраняются.

Чтобы настроить локальную сборку, оставьте имя темы `fabric.tdesktop-theme` и скопируйте [пример theme.ini](themes/telegram/theme.ini) в `~/.config/ayugram/theme.ini`, если своего файла ещё нет. После сохранения полностью выйдите из AyuGram через меню в трее и запустите клиент заново. Пересобирать приложение или архив темы при этом не нужно.

- В `[glass]` параметр `chat` задаёт оттенок фона переписки. Параметры `chat-opacity`, `dialogs-opacity`, `folders-opacity` и `header-opacity` задают непрозрачность от 0 до 1. Для фона переписки нужны стандартные обои темы.
- В `[colors]` задавайте цвета шестью шестнадцатеричными цифрами. Например, `msgInBg` и `msgOutBg` меняют фон входящих и исходящих сообщений. Полный список ключей есть в [палитре](themes/telegram/colors.tdesktop-theme).
- Чтобы вернуть значение по умолчанию, удалите строку. Чтобы сбросить всё, переименуйте `theme.ini` и перезапустите клиент.

В `~/.config/hypr/conf/rules.lua` для AyuGram включено размытие. Для Telegram Desktop по-прежнему действует непрозрачность всего окна 86% в фокусе, 80% в фоне и 100% при просмотре медиа и в полноэкранном режиме.

[Патч](themes/telegram/ayugram-7.2.9.patch) применяется через `git apply` в корне распакованных [исходников AyuGram 7.2.9](https://github.com/AyuGram/AyuGramDesktop/releases/tag/v7.2.9). Для этой сборки использован `libtg_owt 1:r513.a9d098a-1`. Версия r572 несовместима с интерфейсом звонков этого релиза.

Меню и ссылки открывают клиент через [скрипт запуска](themes/telegram/launch-ayugram). После обновления пакета `ayugram-desktop-bin 7.2.9-1` он автоматически выбирает `/usr/bin/AyuGram`. Чтобы вернуться к системной версии раньше, выйдите из AyuGram через трей, выполните `chmod -x ~/.local/opt/ayugram-fabric/AyuGram` и откройте приложение из меню. Для возврата к локальной сборке замените `-x` на `+x`.
