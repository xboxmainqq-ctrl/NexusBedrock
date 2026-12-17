package com.nexus.bedrock

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

private val Night = Color(0xFF090B12)
private val Panel = Color(0xFF141824)
private val Violet = Color(0xFF9B7BFF)
private val Muted = Color(0xFF9299AA)

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent { NexusApp() }
    }
}

@Composable
private fun NexusApp() {
    var page by remember { mutableStateOf("Home") }
    MaterialTheme(colorScheme = darkColorScheme(background = Night, surface = Panel, primary = Violet, onBackground = Color.White, onSurface = Color.White)) {
        Scaffold(
            containerColor = Night,
            bottomBar = {
                NavigationBar(containerColor = Panel) {
                    listOf("Home", "Modules", "HUD", "Worlds", "Settings").forEach { item ->
                        NavigationBarItem(
                            selected = page == item,
                            onClick = { page = item },
                            icon = { Text(when (item) { "Home" -> "⌂"; "Modules" -> "◈"; "HUD" -> "▦"; "Worlds" -> "◎"; else -> "⚙" }) },
                            label = { Text(item, fontSize = 10.sp) },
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
                    "Modules" -> ModulesScreen()
                    "HUD" -> HudScreen()
                    "Worlds" -> WorldsScreen()
                    else -> SettingsScreen()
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
                QuickCard("Worlds", "Saved places", Modifier.weight(1f)) { onNavigate("Worlds") }
            }
        }
        item { SectionTitle("PROJECT STATUS") }
        item { InfoCard("Companion app", "Interface prototype", "Core screens are being built.") }
        item { InfoCard("Bedrock connection", "Not connected", "Live game sync is not implemented yet; compatibility is being investigated.") }
        item { Text("NEXUS BEDROCK is an independent companion project.", color = Muted, fontSize = 11.sp, modifier = Modifier.padding(vertical = 12.dp)) }
    }
}

@Composable
private fun ModulesScreen() {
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
            var enabled by remember { mutableStateOf(index == 0) }
            Surface(color = Panel, shape = RoundedCornerShape(16.dp)) {
                Row(Modifier.fillMaxWidth().padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
                    Column(Modifier.weight(1f)) {
                        Text(modules[index].first, color = Color.White, fontWeight = FontWeight.SemiBold)
                        Spacer(Modifier.height(4.dp))
                        Text(modules[index].second, color = Muted, fontSize = 11.sp)
                    }
                    Switch(checked = enabled, onCheckedChange = { enabled = it })
                }
            }
        }
    }
}

@Composable
private fun HudScreen() {
    var scale by remember { mutableFloatStateOf(1f) }
    var opacity by remember { mutableFloatStateOf(0.85f) }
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
        Slider(value = scale, onValueChange = { scale = it }, valueRange = 0.5f..1.5f)
        Text("Opacity: " + (opacity * 100).toInt() + "%", color = Color.White)
        Slider(value = opacity, onValueChange = { opacity = it }, valueRange = 0.2f..1f)
        Text("This is an editor preview, not an overlay inside Minecraft.", color = Muted, fontSize = 12.sp)
    }
}

@Composable
private fun WorldsScreen() {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionTitle("WORLD TOOLKIT")
        InfoCard("Saved markers", "No markers yet", "World marker import/export will be added after the Bedrock add-on format is validated.")
        InfoCard("Add-on manager", "Coming next", "Manage locally stored .mcpack files in a future version.")
    }
}

@Composable
private fun SettingsScreen() {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionTitle("PREFERENCES")
        InfoCard("Appearance", "Dark / violet", "NEXUS visual theme")
        InfoCard("About", "Version 0.1.0", "Android companion prototype")
        InfoCard("Integration", "Manual handoff first", "No background access to Minecraft process or game memory.")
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
