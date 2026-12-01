<p align="center"><img src="assets/zecat.png" width="80" height="80" alt="Zecat"></p>
<h1 align="center">Zecat</h1>
<p align="center">在 Ubuntu 顶栏打开、恢复和管理 Zellij 会话。<br>Open, restore and manage Zellij sessions from the Ubuntu top bar.</p>
<p align="center"><a href="#sessions">会话操作</a> · <a href="#install">安装指南</a> · <a href="#english">English</a></p>

<a name="sessions"></a>

## ✨ 会话操作

点击顶栏的紫色 **Z**，就能看到每个会话的名称和状态。展开会话菜单，选择下一步操作。

| 会话状态 | 可以做什么 |
| --- | --- |
| 运行中 | **打开**会在默认终端连接会话。**关闭会话**会停止其中的程序，保留 Zellij 已保存的数据。**关闭并删除**会一并清理会话记录。 |
| 已退出 | **恢复并打开**会在默认终端恢复已保存的布局。**删除会话**会永久清理该会话的恢复数据。 |

关闭、删除及关闭并删除都会弹出确认框，显示目标名称和后果，默认选中**取消**。菜单末尾的**退出**只关闭 Zecat，你的终端会话会继续运行。

<a name="install"></a>

## 📦 安装和启动

适用于 **Ubuntu 26.04**。先安装 [Zellij](https://zellij.dev/documentation/installation)，确保图形登录会话的 `PATH` 中能找到 `zellij`。Ubuntu 默认 GNOME 桌面通过 Ubuntu AppIndicators 扩展显示托盘图标。若当前桌面禁用了该扩展，请先启用它。

在项目目录构建并安装软件包。已有 `.deb` 时只需执行最后一行。

```sh
sudo apt install cargo rustc build-essential
bash packaging/build-deb.sh
sudo apt install ./dist/zecat_0.0.1_$(dpkg --print-architecture).deb
```

安装后，在应用列表中打开 **Zecat**，图标会出现在顶栏。下次登录时会自动启动。打开菜单或选择**刷新**即可重新读取会话列表。

### 🌐 界面语言

界面跟随系统语言。要临时指定语言，先从菜单退出，再运行 `ZECAT_LANG=zh zecat` 或 `ZECAT_LANG=en zecat`。

卸载使用 `sudo apt remove zecat`。

<a name="english"></a>

## 🌐 English

Click the purple **Z** in the top bar to see your Zellij sessions. Select a session to open its action menu.

| Session | Available actions |
| --- | --- |
| Running | **Open** attaches in your default terminal. **Kill session** stops its programs and keeps any data Zellij has saved. **Kill and delete** also removes the saved session. |
| Exited | **Restore and open** opens the saved layout in your default terminal. **Delete session** permanently removes its recovery data. |

Each destructive action names the session and explains the consequence in a confirmation dialog. **Cancel** has focus by default. **Refresh** reloads the list. **Quit** closes Zecat and leaves your sessions running.

### 📦 Get started

On Ubuntu 26.04, install Zellij on your graphical session’s `PATH` and enable the AppIndicator extension on GNOME. Run the build and install commands from the project directory. If you already have the `.deb`, run the final command. [Build and install](#install)

Launch **Zecat** from the application grid to use it immediately. It starts automatically on subsequent logins. The interface follows your locale. To switch languages for one run, quit Zecat and launch `ZECAT_LANG=en zecat` or `ZECAT_LANG=zh zecat`. Remove the package with `sudo apt remove zecat`.
