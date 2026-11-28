package studio.shop.orders

import android.os.Bundle
import androidx.appcompat.app.AppCompatActivity

/** Shows one order, read from the back office's API. */
class OrderActivity : AppCompatActivity() {
    private val api = OrdersApi(baseUrl = "https://shop.example.com")
    private var loaded = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val id = intent.getIntExtra("order", 0)

        if (id > 0 && !loaded) {
            api.fetch(id) { order ->
                title = "Order #${order.id}"
                loaded = true
            }
        }
    }

    companion object {
        const val REFRESH_SECONDS = 30
    }
}
