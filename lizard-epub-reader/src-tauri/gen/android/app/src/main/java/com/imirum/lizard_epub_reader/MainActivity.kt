package com.imirum.lizard_epub_reader

import android.os.Bundle
import android.view.ActionMode
import android.view.KeyEvent
import android.view.Menu
import android.view.MenuInflater
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.widget.PopupMenu
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var webView: WebView? = null

  // Set from the page (see LizardBridge): true only while a book is open and the
  // "Volume buttons turn pages" setting is on. Otherwise volume keys change the volume.
  @Volatile private var volumeKeysTurnPages = false

  // Lizard handles back itself (below) rather than using the WebView's history.
  override val handleBackNavigation: Boolean = false

  // The native splash stays until the page has loaded the library (appReady), or 1.5 s at most
  @Volatile private var pageReady = false

  override fun onCreate(savedInstanceState: Bundle?) {
    val splash = installSplashScreen()
    val started = android.os.SystemClock.uptimeMillis()
    splash.setKeepOnScreenCondition { !pageReady && android.os.SystemClock.uptimeMillis() - started < 1500 }
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
    // Android's WebView reports CSS safe-area insets as 0, so keep the app's
    // content clear of the status bar, navigation bar and display cutouts here.
    val content = findViewById<View>(android.R.id.content)
    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
      WindowInsetsCompat.CONSUMED
    }

    // Back always asks the page first: it closes an open dialog, panel or menu, or leaves a
    // book for the library, and returns true. Only when there's nothing to close in the
    // library (it returns false) does back leave the app.
    onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
      override fun handleOnBackPressed() {
        val view = webView
        if (view == null) { leaveApp(); return }
        view.evaluateJavascript("window.lizardBack ? window.lizardBack() : false") { handled ->
          if (handled != "true") leaveApp()
        }
      }

      private fun leaveApp() {
        isEnabled = false
        onBackPressedDispatcher.onBackPressed()
        isEnabled = true
      }
    })
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    // Minimal bridge: the page can only switch volume-key paging and report that it has loaded.
    webView.addJavascriptInterface(LizardBridge(), "LizardAndroid")
  }

  private inner class LizardBridge {
    @JavascriptInterface
    fun setVolumeKeys(enabled: Boolean) {
      volumeKeysTurnPages = enabled
    }

    @JavascriptInterface
    fun appReady() {
      pageReady = true
    }
  }

  // Volume buttons turn pages while reading. Both the press and the release are consumed so
  // the volume doesn't change; the page decides direction (it knows the "swap" setting).
  override fun dispatchKeyEvent(event: KeyEvent): Boolean {
    val dir = when (event.keyCode) {
      KeyEvent.KEYCODE_VOLUME_UP -> "up"
      KeyEvent.KEYCODE_VOLUME_DOWN -> "down"
      else -> null
    }
    if (dir != null && volumeKeysTurnPages) {
      if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
        webView?.evaluateJavascript("window.lizardVolumeKey && window.lizardVolumeKey('$dir')", null)
      }
      return true
    }
    return super.dispatchKeyEvent(event)
  }

  // Lizard shows its own selection bar (highlight, underline, copy, define), so Android's
  // floating Copy / Select all / Share menu is replaced with an empty, invisible one. The
  // WebView sees an active menu, so it keeps the selection and its drag handles, but its
  // menu items are never created. (Returning null would make the system build its default
  // menu instead.) Other action-mode types behave as normal.
  override fun onWindowStartingActionMode(callback: ActionMode.Callback?, type: Int): ActionMode? {
    if (type != ActionMode.TYPE_FLOATING || callback == null) {
      return super.onWindowStartingActionMode(callback, type)
    }
    return SilentActionMode(callback)
  }

  private inner class SilentActionMode(private val callback: ActionMode.Callback) : ActionMode() {
    private val menu: Menu = PopupMenu(this@MainActivity, window.decorView).menu
    private var finished = false

    init { type = TYPE_FLOATING }

    override fun finish() {
      if (finished) return
      finished = true
      callback.onDestroyActionMode(this)
    }
    override fun getMenu(): Menu = menu
    override fun getMenuInflater(): MenuInflater = this@MainActivity.menuInflater
    override fun invalidate() {}
    override fun setTitle(title: CharSequence?) {}
    override fun setTitle(resId: Int) {}
    override fun setSubtitle(subtitle: CharSequence?) {}
    override fun setSubtitle(resId: Int) {}
    override fun getTitle(): CharSequence? = null
    override fun getSubtitle(): CharSequence? = null
    override fun setCustomView(view: View?) {}
    override fun getCustomView(): View? = null
  }
}
