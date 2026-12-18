@file:OptIn(androidx.media3.common.util.UnstableApi::class)
package com.rmusic.nativeapp.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*

@Composable
fun StudioTabs(current: String, options: List<Pair<String, String>>, change: (String) -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalMobileColors.current
    Row(modifier.horizontalScroll(rememberScrollState()).heightIn(min = 37.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((id, label) in options) {
            val selected = current == id
            val source = remember { androidx.compose.foundation.interaction.MutableInteractionSource() }
            val pressed by source.collectIsPressedAsState()
            val scale by androidx.compose.animation.core.animateFloatAsState(
                if (pressed && !LocalReducedMotion.current) .95f else 1f, tween(140, easing = MobileEase), label = "tab press")
            Text(label, Modifier.scale(scale).clip(PillShape).background(if (selected) colors.text else colors.pill)
                .clickable(interactionSource = source, indication = null, role = androidx.compose.ui.semantics.Role.Tab) { change(id) }
                .padding(horizontal = 14.dp, vertical = 7.dp),
                color = if (selected) colors.background else colors.secondary, fontSize = 13.sp,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium, maxLines = 1)
        }
    }
}
@Composable
fun PillAction(title:String,icon:ImageVector?=null,active:Boolean=false,enabled:Boolean=true,onClick:()->Unit) {
    Row(Modifier.heightIn(min=40.dp).clip(PillShape)
        .background(if(active)MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.surfaceVariant.copy(alpha=.7f))
        .clickable(enabled=enabled,onClick=onClick).padding(horizontal=13.dp,vertical=9.dp),verticalAlignment=Alignment.CenterVertically,horizontalArrangement=Arrangement.spacedBy(6.dp)) {
        val color=if(!enabled)MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha=.4f) else if(active)MaterialTheme.colorScheme.onPrimary else MaterialTheme.colorScheme.onSurface
        if(icon!=null) Icon(icon,null,Modifier.size(17.dp),tint=color)
        Text(title,color=color,style=MaterialTheme.typography.labelLarge,maxLines=1)
    }
}

@Composable
fun StudioField(value:String,change:(String)->Unit,label:String,modifier:Modifier=Modifier,visualTransformation:VisualTransformation=VisualTransformation.None,options:KeyboardOptions=KeyboardOptions.Default,submit:(()->Unit)?=null) {
    Column(modifier,verticalArrangement=Arrangement.spacedBy(6.dp)) {
        Text(label,color=MaterialTheme.colorScheme.onSurfaceVariant,style=MaterialTheme.typography.labelMedium)
        BasicTextField(value,change,Modifier.fillMaxWidth().heightIn(min=48.dp).clip(RoundedCornerShape(12.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant.copy(alpha=.65f)).padding(horizontal=14.dp,vertical=13.dp),
            textStyle=MaterialTheme.typography.bodyLarge.copy(color=MaterialTheme.colorScheme.onSurface),singleLine=true,
            visualTransformation=visualTransformation,keyboardOptions=options,
            keyboardActions=KeyboardActions(onDone={submit?.invoke()},onSearch={submit?.invoke()}))
    }
}

@Composable
fun SmallCaption(value:String,modifier:Modifier=Modifier) {
    Text(value,modifier,color=MaterialTheme.colorScheme.onSurfaceVariant,style=MaterialTheme.typography.labelSmall,maxLines=1,overflow=TextOverflow.Ellipsis)
}

@Composable
fun SearchBarRow(value:String,onChange:(String)->Unit,onSearch:()->Unit) {
    val keyboard=androidx.compose.ui.platform.LocalSoftwareKeyboardController.current
    val submit={keyboard?.hide();onSearch()}
    Row(Modifier.fillMaxWidth().padding(horizontal=20.dp,vertical=5.dp).height(44.dp).clip(PillShape).background(LocalMobileColors.current.pill),verticalAlignment=Alignment.CenterVertically) {
        IconButton(submit,Modifier.size(44.dp)){Icon(Icons.Rounded.Search,"搜索",Modifier.size(19.dp),tint=MaterialTheme.colorScheme.onSurfaceVariant)}
        BasicTextField(value,onChange,Modifier.weight(1f),textStyle=MaterialTheme.typography.bodyMedium.copy(color=MaterialTheme.colorScheme.onSurface),singleLine=true,
            keyboardOptions=KeyboardOptions(imeAction=ImeAction.Search),keyboardActions=KeyboardActions(onSearch={submit()}),
            decorationBox={inner->Box {if(value.isEmpty())Text("搜索歌曲、艺术家、专辑",color=MaterialTheme.colorScheme.onSurfaceVariant,style=MaterialTheme.typography.bodyMedium);inner()}})
        if(value.isNotEmpty())IconButton({onChange("")},Modifier.size(44.dp)){Icon(Icons.Rounded.Close,"清除",Modifier.size(17.dp))}
    }
}
