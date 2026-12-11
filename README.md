# Fabric shell

Десктоп-шелл для Hyprland (Wayland / gtk-layer-shell) на [Fabric](https://github.com/Fabric-Development/fabric): стеклянный macOS-подобный бар,
лаунчер вместо rofi, календарь, заметки Dayline, музыка, звук, сеть, системный монитор, лимиты Claude,
уведомления, голосовой ввод и диалоги пароля.

![Бар с лимитами Claude, сетью, яркостью и громкостью](screenshots/bar-brightness-mock.png)

Все новые снимки в этом README сделаны в отдельном worktree с `FABRIC_MOCK=1`. Mock-режим подставляет
стабильные значения для CPU/RAM/GPU, сети, звука, музыки, Claude, рабочих пространств, календаря,
уведомлений и голосового OSD.

## Лаунчер

`Super+D`. Пока поле пустое, видна только строка поиска; результаты выезжают по мере ввода.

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
| `lock`, `suspend`, `reboot`, `shutdown`, `logout` | питание; опасные действия просят второй `Enter` |
| `> htop` | команда в терминале (`st`) или в фоне |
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

Клик по часам открывает календарь, по статистике слева — системный монитор, по сети — Wi-Fi/Ethernet,
по громкости — устройства вывода и ввода. Наведение на яркость показывает слайдер; колесо меняет её на 5%.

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
`jq`, `copyq`, `st`, `chromium`, `wl-clipboard`, `wtype`, `hyprlock`, `hyprsunset`, шрифты Inter и JetBrainsMono Nerd Font.

```sh
python -m venv ~/.config/fabric/.venv
~/.config/fabric/.venv/bin/pip install -r ~/.config/fabric/requirements.txt
~/.config/fabric/.venv/bin/python ~/.config/fabric/config.py --check
~/.config/fabric/launch.sh
```

Хоткеи вызывают `action.sh <action>`:

- `toggle-launcher`, `toggle-dayline`, `toggle-messages`, `toggle-voice`, `toggle-notifications`, `toggle-music`, `toggle-control`, `show-volume-osd`.

### Mock-режим для снимков

В отдельном worktree или на стенде без реальных источников данных:

```sh
FABRIC_MOCK=1 ./launch.sh
```

Режим не запускает системные скрипты, не обращается к сети и не использует микрофон; данные находятся в
`services/mock.py`.

Проверка изоляции:

```sh
FABRIC_MOCK=1 ~/.config/fabric/.venv/bin/python test_mock.py
FABRIC_MOCK=1 ~/.config/fabric/.venv/bin/python test_wayland.py
```

## Устройство

`config.py` собирает модули из `modules/`: каждый — папка с классом `Module` (окна, логика, стили),
данные берутся из `services/`, окна строятся на `shared/` (базовые окна, UI-кит). `style.css` — порядок
подключения стилей, токены — `DESIGN.md` / `styles/tokens.css`. Подробно — в [ARCHITECTURE.md](ARCHITECTURE.md).
