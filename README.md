# Fabric shell

Десктоп-шелл для Hyprland (Wayland / gtk-layer-shell) на [Fabric](https://github.com/Fabric-Development/fabric): стеклянный macOS-подобный бар,
лаунчер вместо rofi, календарь, заметки Dayline, музыка, звук, сеть, системный монитор, лимиты Claude,
уведомления, голосовой ввод и диалоги пароля.

![Рабочий стол с часами и открытым центром управления](screenshots/desktop-mock.png)

[Панель поверх терминала](screenshots/control-glass.png) · [Верхний бар](screenshots/bar-brightness-mock.png) · [Обои из примера](themes/wallpapers/coast.png) · [Сравнение десяти фонов](screenshots/wallpapers-mock.png) · [Обзор интерфейса](UI-REVIEW.md)

Снимки интерфейса в этом README сделаны в GTK с `FABRIC_MOCK=1`. Mock-режим подставляет
стабильные значения для CPU/RAM/GPU, сети, звука, музыки, Claude, рабочих пространств, календаря,
уведомлений и голосового OSD.

## Лаунчер

`Super+D` открывает поиск. Под пустым полем видны режимы поиска и часто запускаемые приложения. Нажмите на режим или введите его префикс. В списке результатов стрелки и Tab меняют выбор, Enter запускает действие.

| Пустой | Приложения | Калькулятор |
|---|---|---|
| ![](screenshots/launcher-empty.png) | ![](screenshots/launcher-apps.png) | ![](screenshots/launcher-calc.png) |

| Сайты | SSH-хосты | Эмодзи |
|---|---|---|
| ![](screenshots/launcher-sites.png) | ![](screenshots/launcher-ssh-mock.png) | ![](screenshots/launcher-emoji.png) |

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

## Панели и окна

Нажмите на часы, чтобы открыть календарь, или на статистику слева, чтобы открыть системный монитор.
Группа значков справа открывает центр управления (`Super+S`). Нажатие на круглый значок Wi-Fi
или Bluetooth переключает связь, на название — открывает настройки. Колесо над группой значков
регулирует громкость. Tab и Shift+Tab перемещают фокус между плитками и их кнопками.
Esc закрывает форму, возвращает на предыдущий экран и затем закрывает панель.

| Центр управления | Bluetooth | Экран |
|---|---|---|
| ![](screenshots/control-mock.png) | ![](screenshots/bluetooth-mock.png) | ![](screenshots/display-mock.png) |

| Календарь | Системный монитор | Claude: 5-часовое и недельное окно |
|---|---|---|
| ![](screenshots/calendar-mock.png) | ![](screenshots/system-monitor-mock.png) | ![](screenshots/claude-mock.png) |

| Dayline (`Super+C`) | Звук | Сеть |
|---|---|---|
| ![](screenshots/dayline-mock.png) | ![](screenshots/sound-mock.png) | ![](screenshots/network-mock.png) |

Dayline хранит заметки локально, поддерживает время, приоритеты, повторения и двустороннюю синхронизацию
с iCloud Reminders. Без iCloud заметки работают локально.

| Музыка (`Super+M`) | Уведомления и центр (`Super+N`) | Голосовой ввод (`Super+V`) |
|---|---|---|
| ![](screenshots/music-mock.png) | ![](screenshots/notification-center-mock.png) | ![](screenshots/voice-mock.png) |

В плеере пробел управляет воспроизведением, стрелки ← и → перематывают трек на пять секунд.
В центре уведомлений Tab переводит фокус на доступные действия, Enter и пробел запускают выбранное.

| iPhone | Сообщения | Буфер обмена |
|---|---|---|
| ![](screenshots/phone-mock.png) | ![](screenshots/messages-mock.png) | ![](screenshots/launcher-clipboard.png) |

| Popup-уведомления | Пароль polkit/keyring |
|---|---|
| ![](screenshots/notifications.png) | ![](screenshots/auth.png) |

Голосовой OSD не забирает фокус: распознанные фразы печатаются в активное поле. Модель `faster-whisper`
запускается отдельным `uv`-скриптом и использует CUDA при наличии, иначе CPU.

Окно пароля (`modules/auth/`) заменяет три системных диалога:

- **polkit** — когда `pkexec`, `systemctl`, GParted и другие операции просят права;
- **gnome-keyring** — разблокировка и создание связки ключей при запуске приложений;
- **SSH askpass** — парольная фраза ключа и подтверждения для `ssh`, `ssh-add` и `git`.

## Установка

Системные пакеты: `python` 3.14, `gtk3`, `gtk-layer-shell`, `python-gobject`, `pipewire` (`wpctl`, `pactl`), `lm_sensors`,
`jq`, `copyq`, `foot`, `chromium`, `wl-clipboard`, `wtype`, `hyprlock`, `hyprsunset`, шрифты Inter и JetBrainsMono Nerd Font.

Для эффекта стекла включите размытие Hyprland для слоёв `fabric-.*`. Порог `ignore_alpha` должен
быть ниже непрозрачности самого лёгкого слоя стекла. На снимках использован порог 0,1. Исключите из размытия
слои `fabric-desktop-clock.*` и `fabric-backdrop.*`. Обои из примера устанавливаются отдельно.

```sh
python -m venv ~/.config/fabric/.venv
~/.config/fabric/.venv/bin/pip install -r ~/.config/fabric/requirements.txt
~/.config/fabric/.venv/bin/python ~/.config/fabric/config.py --check
~/.config/fabric/launch.sh
```

Хоткеи вызывают `action.sh <action>`:

- `toggle-launcher`, `toggle-dayline`, `toggle-messages`, `toggle-voice`, `toggle-notifications`, `toggle-music`, `toggle-control`, `show-volume-osd`.

### Смешанная палитра Graphite

[Локальные профили и сравнение](themes/graphite/README.md) позволяют отдельно подобрать плотность фона для кода, переписки и панели. В профиле M непрозрачность Foot составляет 72%, верхней панели Fabric 48%, всплывающих окон 69%.

### Тема Discord

Для **Discord Phoenix с Sunbird** установите [Fabric Graphite](themes/discord/phoenix/fabric.theme.css) в каталог тем и выберите её в Sunbird. Из корня проекта в Linux выполните

```sh
install -Dm644 themes/discord/phoenix/fabric.theme.css ~/.local/share/discord-phoenix/sunbird/themes/fabric.theme.css
```

Для обновления повторите команду. Sunbird подхватывает изменения активной темы без перезапуска. Внешние симлинки он не читает.

В `~/.config/hypr/conf/rules.lua` для `com.discord.libdiscord` включено размытие. В смешанном профиле непрозрачность окна составляет 87% в фокусе и в фоне, 100% в полноэкранном режиме. Phoenix смешивает с обоями всё окно, включая подписи и аватары. Поэтому в теме светлые подписи и отдельный графитовый фон для списка чатов.

Для **Vesktop с Vencord** используйте [версию с горизонтальным списком серверов](themes/discord/fabric.theme.css). Включите прозрачность окна в Vencord. Эта версия задаёт прозрачность фона в CSS.

### Тема Telegram и AyuGram

Скрипт `themes/telegram/build.sh` собирает `themes/telegram/fabric.tdesktop-theme`. В разделе «Настройки чатов» откройте «Фон чата», нажмите «Выбрать из файла» и выберите собранную тему. В английском интерфейсе это **Chat wallpaper → Choose from file → Keep changes**.

В Hyprland локальная сборка AyuGram по умолчанию использует для фона переписки `#636366` с непрозрачностью 16%. В смешанном профиле фон переписки имеет оттенок `#292630` и непрозрачность 24%. Фон сообщений и поля ввода остаётся плотным. Текст, фотографии и аватары сохраняют полную непрозрачность. Собственные обои чатов и выбранный вручную шрифт сохраняются.

Чтобы настроить локальную сборку, оставьте имя темы `fabric.tdesktop-theme` и скопируйте [пример theme.ini](themes/telegram/theme.ini) в `~/.config/ayugram/theme.ini`, если своего файла ещё нет. После сохранения полностью выйдите из AyuGram через меню в трее и запустите клиент заново. Пересобирать приложение или архив темы при этом не нужно.

- В `[glass]` параметр `chat` задаёт оттенок фона переписки. Параметры `chat-opacity`, `dialogs-opacity`, `folders-opacity` и `header-opacity` задают непрозрачность от 0 до 1. Для фона переписки нужны стандартные обои темы.
- В `[colors]` задавайте цвета шестью шестнадцатеричными цифрами. Например, `msgInBg` и `msgOutBg` меняют фон входящих и исходящих сообщений. Полный список ключей есть в [палитре](themes/telegram/colors.tdesktop-theme).
- Чтобы вернуть значение по умолчанию, удалите строку. Чтобы сбросить всё, переименуйте `theme.ini` и перезапустите клиент.

В `~/.config/hypr/conf/rules.lua` для AyuGram включено размытие. Для Telegram Desktop по-прежнему действует непрозрачность всего окна 86% в фокусе, 80% в фоне и 100% при просмотре медиа и в полноэкранном режиме.

[Патч](themes/telegram/ayugram-7.2.9.patch) применяется через `git apply` в корне распакованных [исходников AyuGram 7.2.9](https://github.com/AyuGram/AyuGramDesktop/releases/tag/v7.2.9). Для этой сборки использован `libtg_owt 1:r513.a9d098a-1`. Версия r572 несовместима с интерфейсом звонков этого релиза.

Меню и ссылки открывают клиент через [скрипт запуска](themes/telegram/launch-ayugram). После обновления пакета `ayugram-desktop-bin 7.2.9-1` он автоматически выбирает `/usr/bin/AyuGram`. Чтобы вернуться к системной версии раньше, выйдите из AyuGram через трей, выполните `chmod -x ~/.local/opt/ayugram-fabric/AyuGram` и откройте приложение из меню. Для возврата к локальной сборке замените `-x` на `+x`.

### Mock-режим для снимков

В отдельном worktree или на стенде без реальных источников данных:

```sh
FABRIC_MOCK=1 ./launch.sh
```

Режим не запускает системные скрипты, не обращается к сети и не использует микрофон; данные находятся в
`services/mock.py`.

Проверки изоляции, перезапуска и MCP выполняются из корня проекта. Тест окон использует X11 и имитирует вызовы layer-shell.

```sh
FABRIC_MOCK=1 ~/.config/fabric/.venv/bin/python test_mock.py
FABRIC_MOCK=1 G_DEBUG=fatal-criticals ~/.config/fabric/.venv/bin/python test_wayland.py
.venv/bin/python test_launch.py
.venv/bin/python test_mcp.py
```

## Устройство

`config.py` собирает модули из `modules/`: каждый — папка с классом `Module` (окна, логика, стили),
данные берутся из `services/`, окна строятся на `shared/` (базовые окна, UI-кит). `style.css` — порядок
подключения стилей, токены — `DESIGN.md` / `styles/tokens.css`. Подробно — в [ARCHITECTURE.md](ARCHITECTURE.md).
