package dev.mvp

import android.app.Activity
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.InputType
import android.util.Log
import android.util.TypedValue
import android.view.Choreographer
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import java.io.File
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

object CompositorBridge : SurfaceHolder.Callback, Choreographer.FrameCallback {
    init { System.loadLibrary("wayland_core") }
    external fun start(path: String)
    private external fun surface(surface: Surface?, width: Int, height: Int)
    external fun stop()
    external fun clearFrame()
    external fun audioForeground(active: Boolean)
    external fun nativeOnTouch(action: Int, pointerId: Int, x: Float, y: Float)
    external fun nativeOnTouchFrame()
    external fun nativeOnKey(keyCode: Int, isDown: Boolean)
    external fun nativeOnCommitText(text: String)
    external fun nativeOnPreedit(text: String, cursorBegin: Int, cursorEnd: Int)
    external fun nativeOnDeleteSurrounding(beforeBytes: Int, afterBytes: Int)
    var editor: SurfaceView? = null
    var enabled = false
        private set

    fun onImeEnabled(active: Boolean) {
        val view = editor ?: return
        view.post {
            if (view !== editor) return@post
            enabled = active
            val manager = view.context.getSystemService(InputMethodManager::class.java)
            if (active) {
                view.requestFocus()
                manager.restartInput(view)
            } else {
                manager.hideSoftInputFromWindow(view.windowToken, 0)
                manager.restartInput(view)
            }
        }
    }
    private external fun vsync()

    private var vsyncCount = 0
    private var vsyncStartNs = 0L

    override fun doFrame(frameTimeNanos: Long) {
        if (vsyncStartNs == 0L) vsyncStartNs = frameTimeNanos
        vsyncCount++
        val dt = frameTimeNanos - vsyncStartNs
        if (dt >= 1_000_000_000L) {
            val hz = vsyncCount * 1_000_000_000.0 / dt
            android.util.Log.i("MvpVsync", String.format("Choreographer=%.1f Hz (%d frames)", hz, vsyncCount))
            vsyncCount = 0
            vsyncStartNs = frameTimeNanos
        }
        vsync()
        Choreographer.getInstance().postFrameCallback(this)
    }

    override fun surfaceCreated(holder: SurfaceHolder) = Choreographer.getInstance().postFrameCallback(this)
    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {
        if (android.os.Build.VERSION.SDK_INT >= 30) {
            try {
                holder.surface.setFrameRate(120f, Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE)
            } catch (_: Throwable) {}
        }
        surface(holder.surface, width, height)
    }
    override fun surfaceDestroyed(holder: SurfaceHolder) {
        Choreographer.getInstance().removeFrameCallback(this)
        surface(null, 0, 0)
    }
}

private class TerminalInput(val view: SurfaceView) : BaseInputConnection(view, true) {
    private var composing = ""

    override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
        composing = text?.toString().orEmpty()
        val cursor = if (newCursorPosition > 0) composing.length else 0
        val offset = composing.substring(0, cursor).toByteArray().size
        CompositorBridge.nativeOnPreedit(composing, offset, offset)
        return true
    }

    override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
        composing = ""
        CompositorBridge.nativeOnCommitText(text?.toString().orEmpty())
        return true
    }

    override fun finishComposingText(): Boolean {
        if (composing.isNotEmpty()) commitText(composing, 1)
        return true
    }

    override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
        if (beforeLength < 0 || afterLength < 0) return false
        repeat(beforeLength.coerceAtMost(256)) {
            CompositorBridge.nativeOnKey(KeyEvent.KEYCODE_DEL, true)
            CompositorBridge.nativeOnKey(KeyEvent.KEYCODE_DEL, false)
        }
        repeat(afterLength.coerceAtMost(256)) {
            CompositorBridge.nativeOnKey(KeyEvent.KEYCODE_FORWARD_DEL, true)
            CompositorBridge.nativeOnKey(KeyEvent.KEYCODE_FORWARD_DEL, false)
        }
        return true
    }

    override fun deleteSurroundingTextInCodePoints(before: Int, after: Int) =
        deleteSurroundingText(before, after)

    override fun performEditorAction(actionCode: Int): Boolean {
        CompositorBridge.nativeOnKey(KeyEvent.KEYCODE_ENTER, true)
        CompositorBridge.nativeOnKey(KeyEvent.KEYCODE_ENTER, false)
        return true
    }
}

class MainActivity : Activity() {
    companion object {
        private const val TAG = "MvpClient"
    }

    private val handler = Handler(Looper.getMainLooper())
    private val sessionSeq = AtomicInteger(0)
    private lateinit var runtimeDir: File
    private lateinit var launcherView: View
    private lateinit var sessionView: FrameLayout
    private lateinit var surfaceView: SurfaceView
    private lateinit var waylandStatus: TextView
    private lateinit var audioStatus: TextView
    private lateinit var hintText: TextView
    private lateinit var backPill: TextView
    private lateinit var imePill: TextView
    private var imeShown = false
    private var backExpanded = false

    @Volatile
    private var activeProcess: Process? = null
    private var inSession = false
    private var audioTestRunning = false

    private val statusTicker = object : Runnable {
        override fun run() {
            refreshStatus()
            if (!inSession) handler.postDelayed(this, 500)
        }
    }

    private fun dp(value: Int): Int = TypedValue.applyDimension(
        TypedValue.COMPLEX_UNIT_DIP, value.toFloat(), resources.displayMetrics
    ).toInt()

    private fun roundedBg(color: Int, radiusDp: Int, strokeColor: Int = 0, strokeDp: Int = 0) =
        GradientDrawable().apply {
            setColor(color)
            cornerRadius = dp(radiusDp).toFloat()
            if (strokeColor != 0 && strokeDp > 0) setStroke(dp(strokeDp), strokeColor)
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        runtimeDir = File(filesDir, "run")
        check(runtimeDir.mkdirs() || runtimeDir.isDirectory)
        android.system.Os.chmod(runtimeDir.path, 448)

        val xkb = File(filesDir, "xkb")
        for (name in listOf("rules/evdev", "keycodes/mvp", "types/mvp", "compat/mvp", "symbols/mvp")) {
            val file = File(xkb, name)
            file.parentFile!!.mkdirs()
            assets.open("xkb/$name").use { input -> file.outputStream().use { input.copyTo(it) } }
        }
        android.system.Os.setenv("XKB_CONFIG_ROOT", xkb.absolutePath, true)
        android.system.Os.setenv(
            "MVP_TURNIP_PATH",
            File(applicationInfo.nativeLibraryDir, "libvulkan_turnip.so").absolutePath,
            true
        )

        CompositorBridge.start(runtimeDir.absolutePath)

        val root = FrameLayout(this).apply {
            setBackgroundColor(Color.parseColor("#0F1115"))
        }

        surfaceView = createSurfaceView()
        CompositorBridge.editor = surfaceView
        surfaceView.holder.addCallback(CompositorBridge)

        backPill = TextView(this).apply {
            text = "‹"
            setTextColor(Color.WHITE)
            textSize = 14f
            typeface = Typeface.DEFAULT_BOLD
            gravity = Gravity.CENTER
            background = roundedBg(Color.parseColor("#88222834"), 16, Color.parseColor("#55FFFFFF"), 1)
            setPadding(dp(12), dp(6), dp(12), dp(6))
            setOnClickListener {
                if (!backExpanded) {
                    backExpanded = true
                    text = "← 返回启动器"
                    background = roundedBg(Color.parseColor("#CC1F2937"), 16, Color.parseColor("#AA60A5FA"), 1)
                    handler.removeCallbacks(collapseBack)
                    handler.postDelayed(collapseBack, 3000)
                } else {
                    returnToLauncher("floating button")
                }
            }
        }

        imePill = TextView(this).apply {
            text = "⌨"
            setTextColor(Color.WHITE)
            textSize = 14f
            gravity = Gravity.CENTER
            background = roundedBg(Color.parseColor("#88222834"), 16, Color.parseColor("#55FFFFFF"), 1)
            setPadding(dp(10), dp(6), dp(10), dp(6))
            setOnClickListener {
                val manager = getSystemService(InputMethodManager::class.java)
                if (imeShown) {
                    imeShown = false
                    manager.hideSoftInputFromWindow(surfaceView.windowToken, 0)
                } else {
                    imeShown = true
                    CompositorBridge.onImeEnabled(true)
                    surfaceView.postDelayed({
                        surfaceView.requestFocus()
                        manager.showSoftInput(surfaceView, InputMethodManager.SHOW_IMPLICIT)
                    }, 60)
                }
            }
        }

        val pillRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(imePill, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply {
                marginEnd = dp(8)
            })
            addView(backPill, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        }

        sessionView = FrameLayout(this).apply {
            visibility = View.GONE
            addView(surfaceView, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(pillRow, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply {
                gravity = Gravity.TOP or Gravity.END
                topMargin = dp(14)
                marginEnd = dp(14)
            })
        }

        launcherView = createLauncherView()
        root.addView(sessionView, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        root.addView(launcherView, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        setContentView(root)
        requestHighRefreshRate()
        refreshStatus()
    }

    private fun requestHighRefreshRate() {
        try {
            val disp = if (android.os.Build.VERSION.SDK_INT >= 30) display else @Suppress("DEPRECATION") windowManager.defaultDisplay
            val best = disp?.supportedModes?.maxByOrNull { it.refreshRate }
            if (best != null && best.refreshRate > 61f) {
                val lp = window.attributes
                lp.preferredDisplayModeId = best.modeId
                lp.preferredRefreshRate = best.refreshRate
                window.attributes = lp
                Log.i(TAG, "Requested high refresh rate mode=${best.modeId} (${best.refreshRate} Hz)")
            }
        } catch (t: Throwable) {
            Log.w(TAG, "requestHighRefreshRate failed: ${t.message}")
        }
    }

    private val collapseBack = Runnable {
        backExpanded = false
        backPill.text = "‹"
        backPill.background = roundedBg(Color.parseColor("#88222834"), 16, Color.parseColor("#55FFFFFF"), 1)
    }

    private fun createSurfaceView(): SurfaceView = object : SurfaceView(this@MainActivity) {
        override fun onCheckIsTextEditor() = true
        override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
            if (!CompositorBridge.enabled) return null
            info.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI or EditorInfo.IME_ACTION_NONE
            info.initialSelStart = 0
            info.initialSelEnd = 0
            return TerminalInput(this)
        }

        override fun onTouchEvent(event: MotionEvent): Boolean {
            val action = when (event.actionMasked) {
                MotionEvent.ACTION_POINTER_DOWN -> MotionEvent.ACTION_DOWN
                MotionEvent.ACTION_POINTER_UP -> MotionEvent.ACTION_UP
                else -> event.actionMasked
            }
            if (action == MotionEvent.ACTION_DOWN) {
                requestFocus()
            }
            val indices = if (action == MotionEvent.ACTION_MOVE) 0 until event.pointerCount
            else event.actionIndex..event.actionIndex
            for (i in indices) {
                CompositorBridge.nativeOnTouch(action, event.getPointerId(i), event.getX(i), event.getY(i))
            }
            if (action == MotionEvent.ACTION_MOVE) {
                CompositorBridge.nativeOnTouchFrame()
            }
            return true
        }

        override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
            if (code == KeyEvent.KEYCODE_BACK || code == KeyEvent.KEYCODE_VOLUME_UP ||
                code == KeyEvent.KEYCODE_VOLUME_DOWN) return super.onKeyDown(code, event)
            if (event.repeatCount == 0) CompositorBridge.nativeOnKey(code, true)
            return true
        }

        override fun onKeyUp(code: Int, event: KeyEvent): Boolean {
            if (code == KeyEvent.KEYCODE_BACK || code == KeyEvent.KEYCODE_VOLUME_UP ||
                code == KeyEvent.KEYCODE_VOLUME_DOWN) return super.onKeyUp(code, event)
            CompositorBridge.nativeOnKey(code, false)
            return true
        }
    }.apply {
        isFocusableInTouchMode = true
        visibility = View.GONE
    }

    private fun createStatusPill(): TextView = TextView(this).apply {
        textSize = 12f
        setPadding(dp(10), dp(5), dp(10), dp(5))
        background = roundedBg(Color.parseColor("#1B2029"), 10, Color.parseColor("#2E3748"), 1)
    }

    private fun createCard(
        title: String,
        subtitle: String,
        accentHex: String,
        badge: String,
        onClick: () -> Unit
    ): View {
        val card = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            background = roundedBg(Color.parseColor("#181C24"), 16, Color.parseColor("#2B3342"), 1)
            setPadding(dp(18), dp(18), dp(18), dp(18))
            isClickable = true
            isFocusable = true
            setOnClickListener { onClick() }
        }

        val dot = View(this).apply {
            background = roundedBg(Color.parseColor(accentHex), 8)
        }
        card.addView(dot, LinearLayout.LayoutParams(dp(10), dp(40)).apply {
            marginEnd = dp(14)
        })

        val textCol = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }
        textCol.addView(TextView(this).apply {
            text = title
            setTextColor(Color.parseColor("#F3F4F6"))
            textSize = 17f
            typeface = Typeface.DEFAULT_BOLD
        })
        textCol.addView(TextView(this).apply {
            text = subtitle
            setTextColor(Color.parseColor("#9CA3AF"))
            textSize = 13f
            setPadding(0, dp(3), 0, 0)
        })
        card.addView(textCol, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))

        card.addView(TextView(this).apply {
            text = badge
            setTextColor(Color.parseColor(accentHex))
            textSize = 12f
            typeface = Typeface.DEFAULT_BOLD
            background = roundedBg(Color.parseColor("#222834"), 10)
            setPadding(dp(10), dp(5), dp(10), dp(5))
        })

        return card
    }

    private fun createLauncherView(): View {
        val scroll = ScrollView(this).apply {
            isFillViewport = true
            setBackgroundColor(Color.parseColor("#0F1115"))
        }

        val content = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(dp(28), dp(30), dp(28), dp(30))
        }

        val inner = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            val maxW = dp(640)
            minimumWidth = 0
            layoutParams = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply {
                width = resources.displayMetrics.widthPixels.coerceAtMost(maxW)
            }
        }

        inner.addView(TextView(this).apply {
            text = "Wayland MVP"
            setTextColor(Color.parseColor("#F9FAFB"))
            textSize = 26f
            typeface = Typeface.DEFAULT_BOLD
        })

        inner.addView(TextView(this).apply {
            text = "免 Root 单窗口 Wayland 合成器 · 选择要启动的客户端"
            setTextColor(Color.parseColor("#9CA3AF"))
            textSize = 13f
            setPadding(0, dp(4), 0, dp(14))
        })

        waylandStatus = createStatusPill()
        audioStatus = createStatusPill()
        val statusRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            addView(waylandStatus, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT).apply {
                marginEnd = dp(10)
            })
            addView(audioStatus, LinearLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        }
        inner.addView(statusRow, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply {
            bottomMargin = dp(20)
        })

        val cardGap = LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply {
            bottomMargin = dp(12)
        }

        val clientScript = File(filesDir, "client.sh")
        val archReady = clientScript.exists() && File(filesDir, "arch/usr/bin/bash").exists()
        val archFirefoxReady = clientScript.exists() && File(filesDir, "arch/usr/bin/firefox").exists() && File(filesDir, "arch/usr/local/bin/run-firefox.sh").exists()
        val archNiriTabletBin = File(filesDir, "arch/opt/niri-tablet/niri")
        val archNiriReady = clientScript.exists() && (archNiriTabletBin.exists() || File(filesDir, "arch/usr/bin/niri").exists())
        val archNiriLabel = if (archNiriTabletBin.exists()) "niri-tablet" else "niri"
        val archVkReady = clientScript.exists() && File(filesDir, "arch/usr/bin/vkcube").exists()
        val archGlReady = clientScript.exists() && File(filesDir, "arch/usr/bin/glmark2-es2-wayland").exists()
        val shmTest = File(filesDir, "shm-test")
        val dmabufTest = File(filesDir, "dmabuf-test")
        val turnipBin = File(filesDir, "bin/libvulkan_turnip.so")
        val directPcmTest = File(filesDir, "pcm-test")
        val guestPcmTest = File(filesDir, "rootfs/usr/local/bin/pcm-test")
        val pcmReady = directPcmTest.exists() || (clientScript.exists() && guestPcmTest.exists())
        val dmabufReady = dmabufTest.exists() && turnipBin.exists()

        inner.addView(
            createCard(
                "Arch niri-tablet",
                if (archNiriReady) "嵌套 $archNiriLabel 平板桌面 + foot · ANGLE/Turnip 零拷贝" else "需先在 Arch 安装 niri",
                "#2DD4BF",
                if (archNiriReady) "启动" else "未就绪"
            ) {
                val niriExec = if (archNiriTabletBin.exists()) "/opt/niri-tablet/niri" else "/usr/bin/niri"
                launchFullscreenClient(
                    "arch-niri",
                    listOf(
                        "/system/bin/sh",
                        clientScript.absolutePath,
                        "arch",
                        "/usr/bin/env",
                        "LD_LIBRARY_PATH=/opt/angle",
                        "ANGLE_DEFAULT_PLATFORM=vulkan",
                        "VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json",
                        "VK_DRIVER_FILES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json",
                        "WINIT_UNIX_BACKEND=wayland",
                        niriExec,
                        "-c",
                        "/root/.config/niri/config.kdl"
                    ),
                    waitForSurfaceMs = 400
                )
            },
            cardGap
        )

        inner.addView(
            createCard(
                "Arch Firefox",
                if (archFirefoxReady) "原生 Wayland Firefox · ANGLE/Turnip 零拷贝" else "需先在 Arch 安装 firefox 与 run-firefox.sh",
                "#FF7139",
                if (archFirefoxReady) "启动" else "未就绪"
            ) {
                launchFullscreenClient(
                    "arch-firefox",
                    listOf(
                        "/system/bin/sh",
                        clientScript.absolutePath,
                        "arch",
                        "/usr/local/bin/run-firefox.sh",
                        "https://www.baidu.com"
                    ),
                    waitForSurfaceMs = 400
                )
            },
            cardGap
        )

        inner.addView(
            createCard(
                "Arch vkcube (3D 零拷贝)",
                if (archVkReady) "Arch Linux ARM (glibc) + Turnip KGSL → dmabuf 零拷贝" else "需先部署 Arch Linux ARM 与 vulkan-tools",
                "#F472B6",
                if (archVkReady) "启动" else "未就绪"
            ) {
                launchFullscreenClient(
                    "arch-vkcube",
                    listOf("/system/bin/sh", clientScript.absolutePath, "arch", "/usr/bin/vkcube", "--wsi", "wayland", "--present_mode", "1"),
                    waitForSurfaceMs = 400
                )
            },
            cardGap
        )

        inner.addView(
            createCard(
                "Arch glmark2 (ANGLE)",
                if (archGlReady) "OpenGL ES 3.2 on ANGLE/Turnip Vulkan 1.3 (dmabuf 零拷贝)" else "需先安装 glmark2",
                "#FB923C",
                if (archGlReady) "启动" else "未就绪"
            ) {
                launchFullscreenClient(
                    "arch-glmark2",
                    listOf(
                        "/system/bin/sh",
                        clientScript.absolutePath,
                        "arch",
                        "/usr/bin/env",
                        "LD_LIBRARY_PATH=/opt/angle",
                        "ANGLE_DEFAULT_PLATFORM=vulkan",
                        "VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json",
                        "VK_DRIVER_FILES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json",
                        "/usr/bin/glmark2-es2-wayland",
                        "-b", "texture",
                        "--fullscreen"
                    ),
                    waitForSurfaceMs = 400
                )
            },
            cardGap
        )

        inner.addView(
            createCard(
                "Arch 终端 (foot)",
                if (archReady) "PRoot + Arch Linux ARM (glibc) · Wayland 终端" else "需先部署 files/arch/",
                "#60A5FA",
                if (archReady) "启动" else "未就绪"
            ) {
                launchFullscreenClient(
                    "arch-foot",
                    listOf("/system/bin/sh", clientScript.absolutePath, "arch"),
                    waitForSurfaceMs = 200
                )
            },
            cardGap
        )

        inner.addView(
            createCard(
                "Foot 终端 (Alpine)",
                if (clientScript.exists()) "PRoot + Alpine Wayland 终端 · 全屏交互" else "缺少 files/client.sh",
                "#38BDF8",
                if (clientScript.exists()) "启动" else "未就绪"
            ) {
                launchFullscreenClient("foot", listOf("/system/bin/sh", clientScript.absolutePath))
            },
            cardGap
        )

        inner.addView(
            createCard(
                "Dmabuf 零拷贝测试 (Turnip)",
                if (dmabufReady) "zwp_linux_dmabuf_v1 → Turnip Vulkan → AHB → 120 FPS" else "缺少 files/dmabuf-test 或 bin/libvulkan_turnip.so",
                "#A78BFA",
                if (dmabufReady) "启动" else "未就绪"
            ) {
                launchFullscreenClient("dmabuf-test", listOf(dmabufTest.absolutePath, turnipBin.absolutePath))
            },
            cardGap
        )

        inner.addView(
            createCard(
                "Shm 帧率测试 (shm-test)",
                if (shmTest.exists()) "彩条色彩、缩放、触控与 120 FPS 验证" else "缺少 files/shm-test",
                "#34D399",
                if (shmTest.exists()) "启动" else "未就绪"
            ) {
                launchFullscreenClient("shm-test", listOf(shmTest.absolutePath))
            },
            cardGap
        )

        inner.addView(
            createCard(
                "音频测试 (1s 440Hz)",
                if (pcmReady) "通过 audio.sock 向 AAudio 输出 1 秒立体声正弦波" else "缺少 files/pcm-test 或 rootfs/usr/local/bin/pcm-test",
                "#FBBF24",
                if (pcmReady) "播放" else "未就绪"
            ) {
                runAudioTest()
            },
            LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT).apply {
                bottomMargin = dp(16)
            }
        )

        hintText = TextView(this).apply {
            text = "提示：全屏运行时可按系统返回键或右上角「‹」按钮退回启动器"
            setTextColor(Color.parseColor("#6B7280"))
            textSize = 12f
        }
        inner.addView(hintText)

        content.addView(inner)
        scroll.addView(content)
        return scroll
    }

    private fun refreshStatus() {
        val wlOk = File(runtimeDir, "wayland-0").exists()
        val auOk = File(runtimeDir, "audio.sock").exists()
        waylandStatus.text = if (wlOk) "● wayland-0 就绪" else "○ wayland-0 启动中"
        waylandStatus.setTextColor(Color.parseColor(if (wlOk) "#34D399" else "#FBBF24"))
        audioStatus.text = if (auOk) "● audio.sock 就绪" else "○ audio.sock 启动中"
        audioStatus.setTextColor(Color.parseColor(if (auOk) "#34D399" else "#FBBF24"))
    }

    private fun baseEnv(): Map<String, String> = mapOf(
        "XDG_RUNTIME_DIR" to runtimeDir.absolutePath,
        "WAYLAND_DISPLAY" to "wayland-0",
        "AUDIO_SOCKET" to File(runtimeDir, "audio.sock").absolutePath,
        "HOME" to filesDir.absolutePath,
        "TMPDIR" to File(filesDir, "tmp").apply { mkdirs() }.absolutePath,
    )

    private fun launchFullscreenClient(label: String, command: List<String>, waitForSurfaceMs: Long = 0) {
        if (command.isEmpty() || !File(command.first()).exists()) {
            hintText.text = "无法启动 $label：缺少 ${command.firstOrNull()}"
            return
        }
        stopActiveProcess()
        val id = sessionSeq.incrementAndGet()
        inSession = true
        backExpanded = false
        handler.removeCallbacks(collapseBack)
        handler.removeCallbacks(statusTicker)
        backPill.text = "‹"
        backPill.background = roundedBg(Color.parseColor("#88222834"), 16, Color.parseColor("#55FFFFFF"), 1)

        launcherView.visibility = View.GONE
        sessionView.visibility = View.VISIBLE
        surfaceView.visibility = View.VISIBLE
        surfaceView.requestFocus()
        CompositorBridge.clearFrame()

        Thread({
            try {
                if (waitForSurfaceMs > 0) {
                    val deadline = System.currentTimeMillis() + 2000
                    while (!surfaceView.holder.surface.isValid && System.currentTimeMillis() < deadline) {
                        Thread.sleep(20)
                    }
                    Thread.sleep(waitForSurfaceMs)
                }
                if (sessionSeq.get() != id || !inSession) return@Thread
                Log.i(TAG, "[$label] starting: ${command.joinToString(" ")}")
                val pb = ProcessBuilder(command)
                    .directory(filesDir)
                    .redirectErrorStream(true)
                pb.environment().putAll(baseEnv())
                val proc = pb.start()
                activeProcess = proc
                proc.inputStream.bufferedReader().useLines { lines ->
                    for (line in lines) {
                        Log.i(TAG, "[$label] $line")
                    }
                }
                val exit = proc.waitFor()
                Log.i(TAG, "[$label] exited code=$exit")
                if (activeProcess === proc) activeProcess = null
                runOnUiThread {
                    if (sessionSeq.get() == id && inSession) {
                        returnToLauncher("$label exited ($exit)")
                    }
                }
            } catch (t: Throwable) {
                val expectedStop = t is java.io.IOException && (sessionSeq.get() != id || !inSession)
                if (expectedStop) {
                    Log.i(TAG, "[$label] log reader closed on session stop")
                } else {
                    Log.e(TAG, "[$label] launch failed", t)
                }
                runOnUiThread {
                    if (sessionSeq.get() == id && inSession) {
                        returnToLauncher("$label error")
                        hintText.text = "启动 $label 失败：${t.message}"
                    }
                }
            }
        }, "mvp-client-$label").start()
    }

    private fun runAudioTest() {
        if (audioTestRunning) return
        val clientScript = File(filesDir, "client.sh")
        val directPcmTest = File(filesDir, "pcm-test")
        val guestPcmTest = File(filesDir, "rootfs/usr/local/bin/pcm-test")
        val cmd = when {
            directPcmTest.exists() -> listOf(directPcmTest.absolutePath, "1")
            clientScript.exists() && guestPcmTest.exists() ->
                listOf("/system/bin/sh", clientScript.absolutePath, "/usr/local/bin/pcm-test", "1")
            else -> {
                hintText.text = "无法运行音频测试：缺少 pcm-test"
                return
            }
        }
        audioTestRunning = true
        hintText.text = "正在通过 audio.sock 播放 1s 440Hz 测试音..."
        Thread({
            try {
                val pb = ProcessBuilder(cmd).directory(filesDir).redirectErrorStream(true)
                pb.environment().putAll(baseEnv())
                val proc = pb.start()
                var lastLine = ""
                proc.inputStream.bufferedReader().useLines { lines ->
                    for (line in lines) {
                        lastLine = line
                        Log.i(TAG, "[audio-test] $line")
                    }
                }
                val code = proc.waitFor()
                runOnUiThread {
                    audioTestRunning = false
                    hintText.text = if (code == 0) "音频测试完成：$lastLine" else "音频测试失败 (code=$code)：$lastLine"
                }
            } catch (t: Throwable) {
                Log.e(TAG, "[audio-test] failed", t)
                runOnUiThread {
                    audioTestRunning = false
                    hintText.text = "音频测试异常：${t.message}"
                }
            }
        }, "mvp-audio-test").start()
    }

    private fun stopActiveProcess() {
        val proc = activeProcess ?: return
        activeProcess = null
        Thread({
            try {
                proc.destroy()
                if (!proc.waitFor(800, TimeUnit.MILLISECONDS)) {
                    proc.destroyForcibly()
                }
            } catch (_: Throwable) {
            }
        }, "mvp-stop-client").start()
    }

    private fun returnToLauncher(reason: String) {
        if (!inSession) return
        Log.i(TAG, "returning to launcher: $reason")
        sessionSeq.incrementAndGet()
        inSession = false
        handler.removeCallbacks(collapseBack)
        stopActiveProcess()
        CompositorBridge.clearFrame()
        imeShown = false
        getSystemService(InputMethodManager::class.java).hideSoftInputFromWindow(surfaceView.windowToken, 0)
        surfaceView.visibility = View.GONE
        sessionView.visibility = View.GONE
        launcherView.visibility = View.VISIBLE
        hintText.text = "已返回启动器（$reason）"
        handler.removeCallbacks(statusTicker)
        handler.post(statusTicker)
    }

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        if (inSession) {
            returnToLauncher("back key")
        } else {
            super.onBackPressed()
        }
    }

    override fun onResume() {
        super.onResume()
        CompositorBridge.audioForeground(true)
        if (!inSession) {
            handler.removeCallbacks(statusTicker)
            handler.post(statusTicker)
        }
    }

    override fun onPause() {
        handler.removeCallbacks(statusTicker)
        CompositorBridge.audioForeground(false)
        super.onPause()
    }

    override fun onDestroy() {
        handler.removeCallbacks(statusTicker)
        handler.removeCallbacks(collapseBack)
        stopActiveProcess()
        CompositorBridge.editor = null
        if (isFinishing) CompositorBridge.stop()
        super.onDestroy()
    }
}
