package com.kodosi.mobile.share

import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.viewModels
import androidx.lifecycle.ViewModel
import androidx.lifecycle.lifecycleScope
import com.kodosi.mobile.KodosiApplication
import com.kodosi.mobile.MainActivity
import kotlinx.coroutines.launch

class ShareActivity : ComponentActivity() {
    class Grants : ViewModel() {
        internal var share: IncomingShare? = null
    }

    private val grants by viewModels<Grants>()
    private val model get() = (application as KodosiApplication).model

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setVisible(false)
        setRecentsScreenshotEnabled(false)
        val fresh = savedInstanceState == null && (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) == 0
        if (fresh && (intent.action == Intent.ACTION_SEND || intent.action == Intent.ACTION_SEND_MULTIPLE)) {
            val error = model.receiveShare(intent) { uri ->
                initialCaller.checkContentUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION) ==
                    PackageManager.PERMISSION_GRANTED
            }
            if (error == null) {
                grants.share = model.incomingShare?.takeIf { it.streams.isNotEmpty() }
            } else {
                Toast.makeText(this, error, Toast.LENGTH_LONG).show()
            }
            val open = Intent(this, MainActivity::class.java).setAction(Intent.ACTION_MAIN)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            startActivity(open)
        }
        // The sending app's temporary grants belong only to this excluded task, never to the main task's history.
        val share = grants.share
        if (share == null) {
            finishAndRemoveTask()
        } else {
            moveTaskToBack(true)
            lifecycleScope.launch {
                share.released.await()
                finishAndRemoveTask()
            }
        }
    }

    override fun onDestroy() {
        if (isFinishing) grants.share?.let(model::dismissShare)
        super.onDestroy()
    }
}
