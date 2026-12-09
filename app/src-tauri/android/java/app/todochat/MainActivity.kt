package app.todochat

import android.content.Intent
import android.graphics.Color
import android.os.Bundle
import android.view.inputmethod.InputMethodManager
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.enableEdgeToEdge

// Kept in app/src-tauri/android/ and copied in by `npm run android:prepare`.
class MainActivity : TauriActivity() {
  private var webView: WebView? = null

  // Set when the app is opened from the "New task" shortcut.
  @Volatile private var compose = false

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    compose = isCompose(intent)
    super.onCreate(savedInstanceState)
  }

  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    if (isCompose(intent)) {
      compose = false
      webView?.post { webView?.evaluateJavascript("window.__todoCompose && window.__todoCompose()", null) }
    }
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    // Black from the first frame: no white or grey flash.
    webView.setBackgroundColor(Color.BLACK)
    webView.addJavascriptInterface(Bridge(), "TodoAndroid")
  }

  private fun isCompose(i: Intent?) = i?.action == ACTION_COMPOSE

  inner class Bridge {
    /** True once after the app was opened from the "New task" shortcut. */
    @JavascriptInterface
    fun takeCompose(): Boolean {
      val c = compose
      compose = false
      return c
    }

    /** Shows the keyboard for the focused message box. */
    @JavascriptInterface
    fun showKeyboard() {
      val view = webView ?: return
      view.postDelayed({
        view.requestFocus()
        getSystemService(InputMethodManager::class.java)?.showSoftInput(view, InputMethodManager.SHOW_IMPLICIT)
      }, 120)
    }
  }

  companion object {
    const val ACTION_COMPOSE = "app.todochat.COMPOSE"
  }
}
