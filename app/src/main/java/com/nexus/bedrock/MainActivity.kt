package com.nexus.bedrock

import android.os.Bundle
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.widget.Toast
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import org.json.JSONArray
import org.json.JSONObject
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.platform.LocalContext

private val Night = Color(0xFF090B12)
private val Panel = Color(0xFF141824)
private val Violet = Color(0xFF9B7BFF)
private val Muted = Color(0xFF9299AA)
private val AccentOptions = listOf(Color(0xFF9B7BFF), Color(0xFF54D6C8), Color(0xFFFFC46B), Color(0xFFFF6B8A), Color.White)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { NexusApp() }
    }
}

@Composable
private fun NexusApp() {
    val context = LocalContext.current
    val prefs = remember { context.getSharedPreferences("nexus_settings", android.content.Context.MODE_PRIVATE) }
    var page by remember { mutableStateOf("Home") }
    MaterialTheme(colorScheme = darkColorScheme(background = Night, surface = Panel, primary = Violet, onBackground = Color.White, onSurface = Color.White)) {
        Scaffold(
            containerColor = Night,
            bottomBar = {
                NavigationBar(containerColor = Panel) {
                    listOf("Home", "Modules", "HUD", "Crosshair", "Worlds", "Settings").forEach { item ->
                        NavigationBarItem(
                            selected = page == item,
                            onClick = { page = item },
                            icon = { Text(when (item) { "Home" -> "⌂"; "Modules" -> "◈"; "HUD" -> "▦"; "Crosshair" -> "✣"; "Worlds" -> "◎"; else -> "⚙" }) },
                            label = { Text(item, fontSize = 9.sp, maxLines = 1) },
                            colors = NavigationBarItemDefaults.colors(selectedIconColor = Violet, selectedTextColor = Violet, indicatorColor = Violet.copy(alpha = 0.15f), unselectedIconColor = Muted, unselectedTextColor = Muted)
                        )
                    }
                }
            }
        ) { padding ->
            Column(Modifier.fillMaxSize().padding(padding).padding(horizontal = 20.dp)) {
                Spacer(Modifier.height(18.dp))
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text("NEXUS", color = Color.White, fontSize = 25.sp, fontWeight = FontWeight.Black, letterSpacing = 3.sp)
                        Text("BEDROCK COMPANION", color = Violet, fontSize = 10.sp, letterSpacing = 2.sp)
                    }
                    Surface(color = Violet.copy(alpha = 0.14f), shape = RoundedCornerShape(50)) {
                        Text("BETA", Modifier.padding(horizontal = 12.dp, vertical = 7.dp), color = Violet, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                    }
                }
                Spacer(Modifier.height(22.dp))
                when (page) {
                    "Home" -> HomeScreen { page = it }
                    "Modules" -> ModulesScreen(prefs)
                    "HUD" -> HudScreen(prefs)
                    "Crosshair" -> CrosshairScreen(prefs)
                    "Worlds" -> WorldsScreen(prefs)
                    else -> SettingsScreen(prefs)
                }
            }
        }
    }
}

@Composable
private fun HomeScreen(onNavigate: (String) -> Unit) {
    LazyColumn(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        item {
            Surface(color = Panel, shape = RoundedCornerShape(24.dp)) {
                Column(Modifier.fillMaxWidth().padding(20.dp)) {
                    Text("YOUR BEDROCK HUB", color = Muted, fontSize = 11.sp, letterSpacing = 1.5.sp)
                    Spacer(Modifier.height(12.dp))
                    Text("Make your\nworld yours.", color = Color.White, fontSize = 30.sp, lineHeight = 35.sp, fontWeight = FontWeight.Bold)
                    Spacer(Modifier.height(10.dp))
                    Text("A companion toolkit for Minecraft Bedrock.", color = Muted, fontSize = 13.sp)
                    Spacer(Modifier.height(18.dp))
                    Button(onClick = { onNavigate("Modules") }, colors = ButtonDefaults.buttonColors(containerColor = Violet), shape = RoundedCornerShape(14.dp)) {
                        Text("Explore modules", color = Night, fontWeight = FontWeight.Bold)
                    }
                }
            }
        }
        item { SectionTitle("QUICK ACCESS") }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                QuickCard("HUD Editor", "Layout preview", Modifier.weight(1f)) { onNavigate("HUD") }
                QuickCard("Crosshair", "Reticle studio", Modifier.weight(1f)) { onNavigate("Crosshair") }
            }
        }
        item { SectionTitle("PROJECT STATUS") }
        item { InfoCard("Companion app", "UI prototype", "Preferences and module selections are now saved locally.") }
        item { InfoCard("Bedrock connection", "Not connected", "Live game sync is not implemented; compatibility is being investigated.") }
        item { Text("NEXUS BEDROCK is an independent companion project.", color = Muted, fontSize = 11.sp, modifier = Modifier.padding(vertical = 12.dp)) }
    }
}

@Composable
private fun ModulesScreen(prefs: android.content.SharedPreferences) {
    val modules = listOf(
        "Coordinates" to "Display position through a supported add-on",
        "Armor status" to "Armor overview concept",
        "Effects" to "Active effect overview concept",
        "Durability" to "Equipment durability concept",
        "Home marker" to "Save a point for your world",
        "Session timer" to "Track a play session"
    )
    LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        item { SectionTitle("UTILITY MODULES") }
        items(modules.size) { index ->
            val key = "module_$index"
            var enabled by remember { mutableStateOf(prefs.getBoolean(key, index == 0)) }
            Surface(color = Panel, shape = RoundedCornerShape(16.dp)) {
                Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(modules[index].first, color = Color.White, fontWeight = FontWeight.SemiBold)
                        Spacer(Modifier.height(4.dp))
                        Text(modules[index].second, color = Muted, fontSize = 11.sp)
                    }
                    Switch(checked = enabled, onCheckedChange = {
                        enabled = it
                        prefs.edit().putBoolean(key, it).apply()
                    })
                }
            }
        }
    }
}

@Composable
private fun HudScreen(prefs: android.content.SharedPreferences) {
    var scale by remember { mutableFloatStateOf(prefs.getFloat("hud_scale", 1f)) }
    var opacity by remember { mutableFloatStateOf(prefs.getFloat("hud_opacity", 0.85f)) }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionTitle("HUD CANVAS")
        Surface(color = Color(0xFF202A28), shape = RoundedCornerShape(22.dp), modifier = Modifier.fillMaxWidth().height(260.dp)) {
            Box(Modifier.fillMaxSize().padding(16.dp)) {
                Text("NEXUS • PREVIEW", color = Color.White.copy(alpha = 0.6f), fontSize = 10.sp)
                Column(Modifier.align(Alignment.TopStart).padding(top = 28.dp).background(Color.Black.copy(alpha = opacity), RoundedCornerShape(8.dp)).padding(10.dp)) {
                    Text("Position: 124, 68, -32", color = Color.White, fontSize = 11.sp)
                    Text("Overworld", color = Color(0xFF9FE3B2), fontSize = 10.sp)
                }
                Text("+", Modifier.align(Alignment.Center), color = Color.White, fontSize = 28.sp)
                Text("PREVIEW ONLY", Modifier.align(Alignment.BottomCenter), color = Color.White.copy(alpha = 0.55f), fontSize = 10.sp)
            }
        }
        Text("Scale: " + (scale * 100).toInt() + "%", color = Color.White)
        Slider(value = scale, onValueChange = { scale = it; prefs.edit().putFloat("hud_scale", it).apply() }, valueRange = 0.5f..1.5f)
        Text("Opacity: " + (opacity * 100).toInt() + "%", color = Color.White)
        Slider(value = opacity, onValueChange = { opacity = it; prefs.edit().putFloat("hud_opacity", it).apply() }, valueRange = 0.2f..1f)
        Text("This is an editor preview, not an overlay inside Minecraft.", color = Muted, fontSize = 12.sp)
    }
}

@Composable
private fun CrosshairScreen(prefs: android.content.SharedPreferences) {
    val context = LocalContext.current
    val styles = listOf("Classic", "Dot", "Circle", "Cross")
    var style by remember { mutableStateOf(prefs.getString("crosshair_style", "Classic") ?: "Classic") }
    var size by remember { mutableFloatStateOf(prefs.getFloat("crosshair_size", 22f)) }
    var thickness by remember { mutableFloatStateOf(prefs.getFloat("crosshair_thickness", 2f)) }
    var colorIndex by remember { mutableIntStateOf(prefs.getInt("crosshair_color", 0).coerceIn(0, AccentOptions.lastIndex)) }
    LazyColumn(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        item { SectionTitle("CROSSHAIR STUDIO") }
        item {
            Surface(color = Color(0xFF202A28), shape = RoundedCornerShape(22.dp), modifier = Modifier.fillMaxWidth().height(190.dp)) {
                Box(Modifier.fillMaxSize()) {
                    Text("LIVE PREVIEW", Modifier.align(Alignment.TopStart).padding(14.dp), color = Color.White.copy(alpha = 0.55f), fontSize = 10.sp)
                    CrosshairPreview(style, size, thickness, AccentOptions[colorIndex], Modifier.align(Alignment.Center).size(110.dp))
                }
            }
        }
        item { Text("STYLE", color = Muted, fontSize = 11.sp, fontWeight = FontWeight.Bold) }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(7.dp)) {
                styles.forEach { option ->
                    val selected = style == option
                    Surface(color = if (selected) Violet.copy(alpha = 0.2f) else Panel, shape = RoundedCornerShape(12.dp), modifier = Modifier.weight(1f).clickable {
                        style = option
                        prefs.edit().putString("crosshair_style", option).apply()
                    }) {
                        Text(option, Modifier.padding(vertical = 12.dp), color = if (selected) Violet else Color.White, fontSize = 10.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                    }
                }
            }
        }
        item { Text("SIZE  " + size.toInt() + " dp", color = Color.White) }
        item { Slider(value = size, onValueChange = { size = it; prefs.edit().putFloat("crosshair_size", it).apply() }, valueRange = 8f..42f) }
        item { Text("THICKNESS  " + thickness.toInt() + " dp", color = Color.White) }
        item { Slider(value = thickness, onValueChange = { thickness = it; prefs.edit().putFloat("crosshair_thickness", it).apply() }, valueRange = 1f..6f, steps = 4) }
        item { Text("COLOR", color = Muted, fontSize = 11.sp, fontWeight = FontWeight.Bold) }
        item {
            Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                AccentOptions.forEachIndexed { index, color ->
                    Surface(color = color, shape = RoundedCornerShape(50), modifier = Modifier.size(32.dp).clickable {
                        colorIndex = index
                        prefs.edit().putInt("crosshair_color", index).apply()
                    }) {
                        if (colorIndex == index) Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            Text("✓", color = Color.Black, fontWeight = FontWeight.Bold)
                        }
                    }
                }
            }
        }
        item {
            Surface(color = Panel, shape = RoundedCornerShape(16.dp)) {
                Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(9.dp)) {
                    Text("IN-GAME OVERLAY", color = Color.White, fontWeight = FontWeight.SemiBold)
                    Text("Show this reticle above Minecraft using Android's display-over-other-apps permission. It is a screen overlay, not a change to Minecraft files.", color = Muted, fontSize = 11.sp)
                    Button(
                        onClick = {
                            if (Settings.canDrawOverlays(context)) {
                                context.startService(Intent(context, CrosshairOverlayService::class.java))
                                Toast.makeText(context, "Crosshair overlay started", Toast.LENGTH_SHORT).show()
                            } else {
                                context.startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:${context.packageName}")))
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                        colors = ButtonDefaults.buttonColors(containerColor = Violet)
                    ) { Text("Show over Minecraft", color = Night, fontWeight = FontWeight.Bold) }
                    OutlinedButton(
                        onClick = {
                            context.stopService(Intent(context, CrosshairOverlayService::class.java))
                            Toast.makeText(context, "Crosshair overlay stopped", Toast.LENGTH_SHORT).show()
                        },
                        modifier = Modifier.fillMaxWidth()
                    ) { Text("Stop overlay", color = Violet) }
                }
            }
        }
        item { Text("The overlay may be hidden by Android or Minecraft on some devices. Grant permission, start it here, then switch to Minecraft to test.", color = Muted, fontSize = 11.sp) }
    }
}

@Composable
private fun CrosshairPreview(style: String, size: Float, thickness: Float, color: Color, modifier: Modifier = Modifier) {
    Canvas(modifier) {
        val cx = this.size.width / 2f
        val cy = this.size.height / 2f
        val arm = size.dp.toPx() / 2f
        val stroke = thickness.dp.toPx()
        when (style) {
            "Dot" -> drawCircle(color, radius = stroke * 1.5f, center = Offset(cx, cy))
            "Circle" -> drawCircle(color, radius = arm / 2f, center = Offset(cx, cy), style = androidx.compose.ui.graphics.drawscope.Stroke(width = stroke))
            "Cross" -> {
                drawLine(color, Offset(cx - arm, cy), Offset(cx + arm, cy), strokeWidth = stroke, cap = StrokeCap.Round)
                drawLine(color, Offset(cx, cy - arm), Offset(cx, cy + arm), strokeWidth = stroke, cap = StrokeCap.Round)
            }
            else -> {
                val gap = arm * 0.28f
                drawLine(color, Offset(cx - arm, cy), Offset(cx - gap, cy), strokeWidth = stroke, cap = StrokeCap.Round)
                drawLine(color, Offset(cx + gap, cy), Offset(cx + arm, cy), strokeWidth = stroke, cap = StrokeCap.Round)
                drawLine(color, Offset(cx, cy - arm), Offset(cx, cy - gap), strokeWidth = stroke, cap = StrokeCap.Round)
                drawLine(color, Offset(cx, cy + gap), Offset(cx, cy + arm), strokeWidth = stroke, cap = StrokeCap.Round)
            }
        }
    }
}

@Composable
private fun WorldsScreen(prefs: android.content.SharedPreferences) {
    val context = LocalContext.current
    var markerName by remember { mutableStateOf("") }
    var x by remember { mutableStateOf("") }
    var y by remember { mutableStateOf("") }
    var z by remember { mutableStateOf("") }
    var dimension by remember { mutableStateOf("Overworld") }
    var markers by remember { mutableStateOf(loadMarkers(prefs)) }
    Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        SectionTitle("WORLD TOOLKIT")
        Surface(color = Panel, shape = RoundedCornerShape(18.dp)) {
            Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("NEW MARKER", color = Color.White, fontWeight = FontWeight.SemiBold, fontSize = 13.sp)
                OutlinedTextField(value = markerName, onValueChange = { markerName = it.take(28) }, label = { Text("Marker name") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(value = x, onValueChange = { x = it.filter { c -> c == '-' || c.isDigit() }.take(8) }, label = { Text("X") }, singleLine = true, modifier = Modifier.weight(1f))
                    OutlinedTextField(value = y, onValueChange = { y = it.filter { c -> c == '-' || c.isDigit() }.take(8) }, label = { Text("Y") }, singleLine = true, modifier = Modifier.weight(1f))
                    OutlinedTextField(value = z, onValueChange = { z = it.filter { c -> c == '-' || c.isDigit() }.take(8) }, label = { Text("Z") }, singleLine = true, modifier = Modifier.weight(1f))
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("Overworld", "Nether", "End").forEach { option ->
                        val selected = dimension == option
                        Surface(color = if (selected) Violet.copy(alpha = 0.2f) else Night, shape = RoundedCornerShape(10.dp), modifier = Modifier.weight(1f).clickable { dimension = option }) {
                            Text(option, Modifier.padding(vertical = 9.dp), color = if (selected) Violet else Muted, fontSize = 10.sp, textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                        }
                    }
                }
                Button(
                    onClick = {
                        val px = x.toIntOrNull()
                        val py = y.toIntOrNull()
                        val pz = z.toIntOrNull()
                        if (markerName.isBlank() || px == null || py == null || pz == null) {
                            Toast.makeText(context, "Enter a name and valid coordinates", Toast.LENGTH_SHORT).show()
                        } else {
                            val next = markers + WorldMarker(markerName.trim(), px, py, pz, dimension)
                            markers = next
                            saveMarkers(prefs, next)
                            markerName = ""; x = ""; y = ""; z = ""
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                    colors = ButtonDefaults.buttonColors(containerColor = Violet)
                ) { Text("Save marker", color = Night, fontWeight = FontWeight.Bold) }
            }
        }
        SectionTitle("SAVED MARKERS  •  " + markers.size)
        if (markers.isEmpty()) {
            InfoCard("No saved markers", "Your list is empty", "Add coordinates above. Markers are stored locally on this device.")
        } else {
            markers.forEachIndexed { index, marker ->
                Surface(color = Panel, shape = RoundedCornerShape(15.dp)) {
                    Column(Modifier.fillMaxWidth().padding(13.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Column(Modifier.weight(1f)) {
                                Text(marker.name, color = Color.White, fontWeight = FontWeight.SemiBold)
                                Text(marker.dimension + "  •  " + marker.x + ", " + marker.y + ", " + marker.z, color = Muted, fontSize = 11.sp)
                            }
                            TextButton(onClick = {
                                val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                clipboard.setPrimaryClip(ClipData.newPlainText(marker.name, "${marker.x}, ${marker.y}, ${marker.z}"))
                                Toast.makeText(context, "Coordinates copied", Toast.LENGTH_SHORT).show()
                            }) { Text("COPY", color = Violet, fontSize = 10.sp) }
                            TextButton(onClick = {
                                markers = markers.filterIndexed { i, _ -> i != index }
                                saveMarkers(prefs, markers)
                            }) { Text("DELETE", color = Color(0xFFFF7B88), fontSize = 10.sp) }
                        }
                    }
                }
            }
        }
        InfoCard("Add-on manager", "Coming next", "Import and manage .mcpack files after validating Android's document handoff.")
    }
}

private data class WorldMarker(val name: String, val x: Int, val y: Int, val z: Int, val dimension: String)

private fun loadMarkers(prefs: android.content.SharedPreferences): List<WorldMarker> {
    return try {
        val array = JSONArray(prefs.getString("world_markers", "[]"))
        (0 until array.length()).mapNotNull { index ->
            val item = array.optJSONObject(index) ?: return@mapNotNull null
            WorldMarker(item.optString("name"), item.optInt("x"), item.optInt("y"), item.optInt("z"), item.optString("dimension", "Overworld"))
        }
    } catch (_: Exception) { emptyList() }
}

private fun saveMarkers(prefs: android.content.SharedPreferences, markers: List<WorldMarker>) {
    val array = JSONArray()
    markers.forEach { marker ->
        array.put(JSONObject().put("name", marker.name).put("x", marker.x).put("y", marker.y).put("z", marker.z).put("dimension", marker.dimension))
    }
    prefs.edit().putString("world_markers", array.toString()).apply()
}

@Composable
private fun SettingsScreen(prefs: android.content.SharedPreferences) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionTitle("PREFERENCES")
        InfoCard("Local storage", "Enabled", "Module switches, HUD values and crosshair settings are saved on this device.")
        InfoCard("About", "Version 0.2.0", "Android companion prototype")
        InfoCard("Integration", "Manual handoff first", "No background access to Minecraft process or game memory.")
        OutlinedButton(onClick = { prefs.edit().clear().apply() }, modifier = Modifier.fillMaxWidth()) {
            Text("Reset saved preferences", color = Violet)
        }
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(text, color = Violet, fontSize = 11.sp, fontWeight = FontWeight.Bold, letterSpacing = 1.6.sp)
}

@Composable
private fun InfoCard(title: String, status: String, detail: String) {
    Surface(color = Panel, shape = RoundedCornerShape(16.dp)) {
        Column(Modifier.fillMaxWidth().padding(16.dp)) {
            Text(title, color = Color.White, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(4.dp))
            Text(status, color = Violet, fontSize = 12.sp)
            Spacer(Modifier.height(6.dp))
            Text(detail, color = Muted, fontSize = 11.sp)
        }
    }
}

@Composable
private fun QuickCard(title: String, subtitle: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    Surface(color = Panel, shape = RoundedCornerShape(16.dp), modifier = modifier.clickable(onClick = onClick)) {
        Column(Modifier.padding(16.dp)) {
            Text(title, color = Color.White, fontWeight = FontWeight.SemiBold)
            Spacer(Modifier.height(6.dp))
            Text(subtitle, color = Muted, fontSize = 11.sp)
        }
    }
}
