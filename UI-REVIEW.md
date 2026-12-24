# Fabric Shell · Обзор интерфейса

Проверил оболочку с UI UX Pro Max и Impeccable. За основу взял привычное серое стекло Fabric и группировку элементов в [центре управления macOS](https://www.apple.com/newsroom/images/2025/06/macos-tahoe-26-makes-the-mac-more-capable-productive-and-intelligent-than-ever/article/Apple-WWDC25-macOS-Tahoe-26-Control-Center-250609_big.jpg.large.jpg).

## Стекло и фон

На снимке показан центр управления поверх терминала в изолированном Hyprland. Строки остаются видны по краям. Внутри панели размытие закрывает их даже в промежутках между плитками.

![Центр управления поверх текста](screenshots/control-glass.png)

[Верхний бар](screenshots/bar-brightness-mock.png) и окна используют один оттенок `#191A24`: 48% непрозрачности у бара и 69% у окон. Убраны светлый кант и блик по верхнему краю. В [центре управления](screenshots/control-mock.png) скругление внешнего фона составляет 24 px, отступ 10 px, скругление плиток 14 px. Внутри каждая плитка добавляет 4% белого. При прокрутке фон остаётся на месте.

## Что изменилось

| Область | Проверенное поведение |
|---|---|
| [Рабочий стол](screenshots/desktop-mock.png) | Боковая панель оставляет часы яркими, пока для них хватает места. На узком экране часы за панелью тускнеют. Активный рабочий стол остаётся виден в длинном списке. |
| [Сеть](screenshots/network-mock.png), [Bluetooth](screenshots/bluetooth-mock.png) и [iPhone](screenshots/phone-mock.png) | Tab достигает отдельных переключателей. Esc закрывает форму и возвращает фокус на сеть. Небольшие колебания сигнала сохраняют фокус. Причина ожидания iPhone видна под списком. |
| [Звук](screenshots/sound-mock.png), [экран](screenshots/display-mock.png) и [плеер](screenshots/music-mock.png) | Значение 100% и длинное имя гарнитуры помещаются рядом с регулятором. Для замены одноимённого пресета нужно подтверждение. Пробел в только что открытом плеере управляет воспроизведением. |
| [Календарь](screenshots/calendar-mock.png) и [Dayline](screenshots/dayline-mock.png) | Стрелки работают на границе месяцев. При ошибке времени фокус переходит к нужному полю. Кнопки выполнения и удаления доступны с клавиатуры. |
| [Поиск](screenshots/launcher-empty.png) и [пароль](screenshots/auth.png) | Режимы доступны по клику. Для перезагрузки и завершения сеанса есть повторное подтверждение. При несовпадении паролей выделяется второе поле. При закрытии оба поля очищаются. |
| [Уведомления](screenshots/notification-center-mock.png) и [сообщения](screenshots/messages-mock.png) | Заголовок с действием доступен через Tab. Параметры ответа, копирование кода и закрытие доступны отдельно. Длинный список действий разбит на строки. |
| [Монитор](screenshots/system-monitor-mock.png), [лимиты](screenshots/claude-mock.png) и [OSD](screenshots/volume-osd.png) | Значения отделены от графиков. Если в баре мало места для подробностей, их можно увидеть в подсказке. |

## Читаемость

| Foot на «Тихоокеанских сумерках» | Та же область после настройки |
|---|---|
| ![Подписи теряются на закате](screenshots/foot-before.png) | ![Серые подписи на плотном стекле](screenshots/foot-after.png) |

В обоих окнах JetBrainsMono Nerd Font 16 px. Непрозрачность фона Foot выросла с 16% до 66%, а коэффициент затемнения текста снизился с 2 до 1,2. На десяти обоях при 1920×1080 я проверил яркость фона под терминалом с шагом в 9 пикселей. Минимальный расчётный контраст основного текста составил 9,06∶1, приглушённых строк 6,15∶1, серых подписей 5,28∶1.

Высота плашек верхней панели выросла с 32 до 40 px. Сверху остаётся 8 px, поэтому окна занимают свою область с учётом всех 48 px панели. Значки трея занимают 20 px, остальные символы 18 px. Активный рабочий стол остаётся виден, когда в трее появляются новые значки.

Для ровной подложки `#101011` расчётный контраст основного текста на стекле составляет 15,42∶1, у вторичного текста на плитке он составляет 8,53∶1. Белый текст на основной кнопке даёт 4,70∶1, при наведении 5,61∶1, на красной кнопке подтверждения 4,57∶1. Расчёт учитывает наложение цветов в sRGB, без тени и обработки композитором.

На чисто белом фоне у основного текста на стекле остаётся лишь 1,15∶1. Размытие убирает мелкие детали, но светлый фон сохраняет яркость. Для этой прозрачности лучше подходят обои с тёмными верхним краем и правой стороной.

В [сравнении десяти новых фонов](screenshots/wallpapers-mock.png) показан один и тот же центр управления в Hyprland при 1920×1080. У «Тихоокеанских сумерек» яркий участок заката слева, а под часами и панелью остаётся тёмный туман. У «Ледяной арки» небо под верхними плитками светлее, и мелкие подписи читаются хуже.

## Проверки и границы

- GTK 3 отрисовал 41 состояние при 1366×768, 1920×1080 и 2560×1440, каждое при 100%, 125% и 150%. Все 369 вариантов поместились в доступную область. На штатных тестовых данных не обнаружено усечённых подписей и пустых доступных имён у кнопок, полей, переключателей и ползунков.
- В отдельном Hyprland с размытием и в Sway при масштабе 150% проверено по 21 состоянию настоящих окон layer-shell. В Hyprland дополнительно проверены переходы по клавиатуре с включёнными анимациями. Отдельно проверены длинные имена, 24 рабочих стола, ошибки, пустые списки и смена обложки.
- [Штатные тесты](README.md#mock-режим-для-снимков) охватывают логику, изоляцию, поведение окон на X11 с имитацией layer-shell, запуск и Dayline MCP. Тест оформления сравнивает непрозрачность и цвет центра и краёв стекла.
- Данные служб подставлены через `FABRIC_MOCK=1`. Переключение физических устройств, авторизация в реальной системе, озвучивание экранным диктором и внешний hyprlock в проверку не входили.

## Обои из примера

Для [coast.png](themes/wallpapers/coast.png) использован встроенный ImageGen. Обои на [снимке рабочего стола](screenshots/desktop-mock.png) независимы от темы и настроек пользователя.

<details>
<summary>Промпт для coast.png</summary>

Create an original landscape photograph for an elegant high-end operating system desktop wallpaper. Wide 16:9 horizontal edge-to-edge image at maximum resolution. Blue hour on a remote Pacific coastal mountain ridge above a calm sea of low drifting fog. The view looks diagonally along sweeping overlapping coastal cliffs from above. A very dark navy forested headland rises up in the lower right, slopes down to the lower left. A farther rocky ridge appears softly from a vast field of silky cool blue-lavender mist on the left. The broad central region is an unbroken quiet mid-to-deep dusty blue field of fog and distant silhouettes, without a busy focal point. Across the upper third, a thin band of glowing peach, coral and blush pink sunset rolls across receding ranges, a few delicate wisps of cloud, fading to cool soft blue high sky. No visible sun. Soft diffuse light, natural premium color grading, gentle rich contrast, deep inky indigo shadows, airy periwinkle, fine mist texture. Minimal, ethereal, art-directed for a calm Apple-inspired desktop. Full bleed landscape photograph only. No human figures, buildings, roads, text, letters, clock, icons, UI, monitor, frame, branding, or watermarks.

</details>
