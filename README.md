<img src="assets/icon.png" width="96" alt="">

# Window Monitor Memory

Reopens each Windows app on the monitor where you last left it. No zones and no setup. Optionally, with the same size and position too.

**[Español más abajo](#español)**

## Use

1. Download `window-monitor-memory.exe` from [Releases](https://github.com/JovacDev/window-monitor-memory/releases) and open it. It lives next to the clock.
2. Move an app to the monitor you want. From then on, it opens there.

The program is not signed, so Windows may show "Windows protected your PC". You can check the source here, compare the published SHA-256, or build it yourself.

Right-click the icon to pause it, start it with Windows, exclude apps, open its data folder or exit. An app must be open to appear in the exclusion list.

To uninstall, untick "Start with Windows", exit, and delete the `.exe` and `%LOCALAPPDATA%\WindowMonitorMemory`.

## How it behaves

- It only acts when a window opens. After that, you can move it freely.
- With "Start with Windows" on, it also places the apps that Windows opened before it.
- "Remember size and position too" in the icon menu also restores the size, the position and whether the window was maximized. It is off by default.
- A second window of an app that is already open stays where it opens.
- If the remembered monitor is disconnected, the app stays where it opens and its memory is kept.
- Splash screens may still appear on the main monitor.

## Limits

- Microsoft Store apps that share one Windows process (such as Settings or Calculator) are ignored.
- Apps running as administrator can only be moved if this program also runs as administrator.
- You may see a window for an instant on the first monitor before it moves.

## Privacy

It makes no network connections. `%LOCALAPPDATA%\WindowMonitorMemory` stores executable names, monitor identifiers and window positions and sizes, plus a small diagnostic log. Window titles are never stored.

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

## Code signing policy

Releases are **not signed yet**. The plan is to apply to [SignPath Foundation](https://signpath.org), which signs open source projects for free. If the project is accepted, this section will name them as the signer.

- Every release is built by [GitHub Actions](.github/workflows/ci.yml) from the public source code. A person will approve each signature.
- Committers and reviewers: [JovacDev](https://github.com/JovacDev). Changes from anyone else are reviewed before they are merged.
- Approvers: [JovacDev](https://github.com/JovacDev).
- Privacy: see [above](#privacy).

## Contributing

Issues and pull requests are welcome. With [Rust](https://rustup.rs) on Windows:

```
cargo test
cargo build --release
```

The icon is drawn by `assets/icon.py`. The decisions live in `src/tracker.rs`, which has no Windows code and can be tested on any system. `tests/real_windows.rs` opens real windows, so close the program before running the tests.

---

## Español

Abre cada app de Windows en el monitor donde la dejaste por última vez. Sin zonas y sin configurar nada. Si quieres, también con el mismo tamaño y posición.

1. Descarga `window-monitor-memory.exe` desde [Releases](https://github.com/JovacDev/window-monitor-memory/releases) y ábrelo. Se queda junto al reloj.
2. Mueve una app al monitor que quieras. A partir de ahí, se abrirá en ese.

El programa no está firmado, así que Windows puede mostrar «Windows protegió su PC». Puedes revisar aquí el código, comparar el SHA-256 publicado o compilarlo tú.

Con clic derecho en el icono puedes pausarlo, iniciarlo con Windows, excluir apps, abrir la carpeta de datos o salir. Para excluir una app, tiene que estar abierta.

Para desinstalarlo, desmarca «Iniciar con Windows», sal y borra el `.exe` y `%LOCALAPPDATA%\WindowMonitorMemory`.

- Solo actúa al abrirse una ventana; después puedes moverla con libertad.
- Con «Iniciar con Windows» activado, también coloca las apps que Windows abrió antes que él.
- «Recordar también tamaño y posición», en el menú del icono, recupera además el tamaño, la posición y si estaba maximizada. Viene desactivado.
- La segunda ventana de una app ya abierta se queda donde se abra.
- Si el monitor recordado no está conectado, no mueve la app y conserva lo recordado.
- No mueve las apps de Microsoft Store que comparten proceso (Configuración, Calculadora…), ni las abiertas como administrador, salvo que él también lo esté.
- No se conecta a internet ni guarda los títulos de las ventanas.

Las versiones aún no están firmadas; la política de firma está [más arriba, en inglés](#code-signing-policy).

Las incidencias y las PR son bienvenidas.

## License

[MIT](LICENSE)
