use super::*;
use std::collections::BTreeMap;

// Do not roll back unrelated preferences the player saved since the last launch.
/// Value written for the "unlimited" frame cap option.
pub(crate) const FPS_UNLIMITED: u64 = 9999;
pub fn fps(settings:&Path, original:&Path, requested:u64)->Result<(),String>{
    if requested>360 && requested!=FPS_UNLIMITED {return Err("帧率超出范围".into());}
    if requested==0 && !original.exists() {return Ok(());}
    guard_path(settings)?;
    guard_path(original)?;
    if !settings.is_file() {return Err("请先运行一次 Roblox 生成用户设置，下次启动将应用帧率".into());}
    let mut text=fs::read_to_string(settings).map_err(io_error)?;
    let re=regex::Regex::new(r#"<int\s+name=["']FramerateCap["']\s*>\s*(\d+)\s*</int>"#).unwrap();
    let mut values=re.captures_iter(&text);
    let cap=values.next().and_then(|c|c.get(1)).ok_or("用户设置中找不到 FramerateCap，未更改帧率")?;
    if values.next().is_some(){return Err("发现多个帧率设置，已跳过".into());}
    let range=cap.range();
    let current=cap.as_str().parse::<u64>().map_err(|e|e.to_string())?;
    let saved=if original.is_file(){
        serde_json::from_slice::<Value>(&fs::read(original).map_err(io_error)?).map_err(|e|format!("帧率备份无效：{e}"))?
    }else{json!({"original":current})};
    let prior=saved["original"].as_u64().ok_or("原始帧率备份无效")?;
    let next=if requested==0 {
        if saved["applied"].as_u64()==Some(current) {prior} else {current}
    } else {
        let prior=if saved["applied"].as_u64()==Some(current){prior}else{current};
        write_json_atomic(original,&json!({"original":prior,"applied":requested}))?;
        requested
    };
    if current!=next {
        text.replace_range(range,&next.to_string());
        write_text_atomic(settings,&text)?;
    }
    if requested==0 {fs::remove_file(original).map_err(io_error)?;}
    Ok(())
}

#[derive(Serialize,Deserialize)]
struct ManagedFlags {
    created: bool,
    original: Map<String,Value>,
    applied: Map<String,Value>,
}

// Only undo a value if it is still the one written by VStarstrap. Restoring the
// previous journal is idempotent, even if the previous process was interrupted.
pub fn flags(dir:&Path,backup:&Path,flags:&Value)->Result<Option<String>,String>{
    let path=dir.join("ClientSettings/ClientAppSettings.json");
    let saved=backup.join("managed-flags.json");
    guard_path(&path)?;
    guard_path(&saved)?;
    let flags=flags.as_object().ok_or("FastFlags 必须是对象")?;
    if flags.is_empty() && !saved.exists(){return Ok(None);}
    let mut current=if path.exists(){
        serde_json::from_slice::<Map<String,Value>>(&fs::read(&path).map_err(io_error)?)
            .map_err(|e|format!("原始 FastFlags 不是有效的 JSON 对象，未改写：{e}"))?
    }else{Map::new()};
    let mut created=!path.exists();
    if saved.exists(){
        let prior:ManagedFlags=serde_json::from_slice(&fs::read(&saved).map_err(io_error)?)
            .map_err(|e|format!("FastFlags 备份清单损坏：{e}"))?;
        if prior.applied==*flags && flags.iter().all(|(k,v)|current.get(k)==Some(v)) {
            return Ok(Some(path.display().to_string()));
        }
        for (key,val) in &prior.applied {
            if current.get(key)!=Some(val) {continue;}
            if let Some(original)=prior.original.get(key) {current.insert(key.clone(),original.clone());}
            else {current.remove(key);}
        }
        if path.exists() {
            if prior.created && current.is_empty() {fs::remove_file(&path).map_err(io_error)?;created=true;}
            else {write_json_atomic(&path,&json!(current))?;}
        }
        fs::remove_file(&saved).map_err(io_error)?;
    }
    if flags.is_empty(){return Ok(None);}
    let original=current.iter().filter(|(k,_)|flags.contains_key(*k)).map(|(k,v)|(k.clone(),v.clone())).collect();
    let journal=ManagedFlags{created,original,applied:flags.clone()};
    write_json_atomic(&saved,&json!(journal))?;
    current.extend(flags.clone());
    write_json_atomic(&path,&Value::Object(current))?;
    Ok(Some(path.display().to_string()))
}

fn allowed(relative:&Path)->bool{
    let first=relative.components().next().and_then(|c|c.as_os_str().to_str()).unwrap_or_default();
    if !normal_path(relative) || relative.components().count()<2 || !matches!(first.to_ascii_lowercase().as_str(),"content"|"shaders"){return false;}
    let ext=relative.extension().and_then(|s|s.to_str()).unwrap_or("").to_ascii_lowercase();
    matches!(ext.as_str(),"png"|"jpg"|"jpeg"|"webp"|"bmp"|"dds"|"tga"|"ktx"|"ogg"|"wav"|"mp3"|"flac"|"ttf"|"otf"|"json"|"mesh"|"tex"|"pack"|"shader"|"hlsl"|"glsl"|"frag"|"vert"|"spv")
}

fn collect(root:&Path)->Result<Vec<PathBuf>,String>{
    guard_path(root)?;
    let mut dirs=vec![root.to_owned()];
    let mut files=Vec::new();
    let mut total=0;
    while let Some(dir)=dirs.pop(){
        for entry in fs::read_dir(dir).map_err(io_error)? {
            let path=entry.map_err(io_error)?.path();
            let meta=fs::symlink_metadata(&path).map_err(io_error)?;
            if is_link(&meta) {return Err(format!("资源包不接受链接：{}",path.display()));}
            let relative=path.strip_prefix(root).map_err(|e|e.to_string())?;
            if relative.components().count()>32 {return Err("资源包目录太深".into());}
            if meta.is_dir(){dirs.push(path);continue;}
            if relative==Path::new("mod.json"){continue;}
            if !meta.is_file() || !allowed(relative){return Err(format!("仅接受 content 或 shaders 下的资源：{}",relative.display()));}
            total+=meta.len();
            if files.len()>=10000 || meta.len()>128<<20 || total>1<<30 {return Err("资源包过大，最多 1 GiB、10000 个文件，单文件 128 MiB".into());}
            files.push(relative.to_owned());
        }
    }
    files.sort();
    if files.is_empty(){return Err("没有可导入的资源文件".into());}
    Ok(files)
}

pub fn import(source:&Path,root:&Path)->Result<(),String>{
    let name=source.file_name().and_then(|v|v.to_str()).filter(|s|!s.trim().is_empty() && normal_path(Path::new(s))).ok_or("资源包名称无效")?;
    guard_path(root)?;
    guard_path(source)?;
    let dest=root.join(name);
    if dest.exists(){return Err(format!("资源包 {name} 已存在，请重命名来源文件夹"));}
    if fs::canonicalize(root).map_err(io_error)?.starts_with(fs::canonicalize(source).map_err(io_error)?) {return Err("不能将 Mods 的上级目录导入自身".into());}
    let files=collect(source)?;
    let stage=tempfile::Builder::new().prefix(".import-").tempdir_in(root).map_err(io_error)?;
    for rel in files {
        let target=stage.path().join(&rel);
        fs::create_dir_all(target.parent().unwrap()).map_err(io_error)?;
        fs::copy(source.join(rel),target).map_err(io_error)?;
    }
    let desc=read_mod_description(source).unwrap_or_else(||"本地 Roblox 资源覆盖包".into());
    write_json_atomic(&stage.path().join("mod.json"),&json!({"description":desc}))?;
    fs::rename(stage.path(),dest).map_err(io_error)
}

type Manifest=BTreeMap<String,bool>;
fn restore(dir:&Path,backup:&Path,manifest:&Manifest)->Result<(),String>{
    for (key,existed) in manifest {
        if !allowed(Path::new(key)){return Err("备份清单含不安全路径，已停止恢复".into());}
        let dest=dir.join(key);
        guard_path(&dest)?;
        if *existed {
            let original=backup.join("original").join(key);
            guard_path(&original)?;
            if !original.is_file(){return Err(format!("缺少资源备份：{key}"));}
        }
    }
    for (key,existed) in manifest {
        let dest=dir.join(key);
        if *existed {write_bytes(&dest,&fs::read(backup.join("original").join(key)).map_err(io_error)?)?;}
        else if dest.exists(){fs::remove_file(dest).map_err(io_error)?;}
    }
    Ok(())
}

enum Source { File(PathBuf), Bytes(std::borrow::Cow<'static, [u8]>) }

pub fn apply(mods:&Path,fonts:&Path,dir:&Path,backup:&Path,cfg:&Value,check:&impl Fn()->Result<(),String>)->Result<Vec<String>,String>{
    let file=backup.join("overlays.json");
    guard_path(&file)?;
    if file.is_file(){
        let prior:Manifest=serde_json::from_slice(&fs::read(&file).map_err(io_error)?).map_err(|e|format!("资源备份清单损坏：{e}"))?;
        restore(dir,backup,&prior)?;
        fs::remove_file(&file).map_err(io_error)?;
    }
    let selected:HashSet<_>=cfg["mods"].as_array().into_iter().flatten().filter(|m|m["enabled"]==true).filter_map(|m|m["id"].as_str()).collect();
    let mut sources=BTreeMap::new();
    let mut conflicts=0;
    let mut folders=fs::read_dir(mods).map_err(io_error)?.collect::<Result<Vec<_>,_>>().map_err(io_error)?;
    folders.sort_by_key(|entry|entry.file_name());
    for entry in folders {
        let folder=entry.path();
        if !selected.contains(format!("mod-{}",stable_id(&folder)).as_str()){continue;}
        for rel in collect(&folder)? {
            let key=rel.to_string_lossy().replace('\\',"/");
            if sources.insert(key.to_lowercase(),(key,Source::File(folder.join(&rel)))).is_some(){conflicts+=1;}
        }
    }
    for (key, bytes) in game_fonts::overlays(fonts, dir, cfg, check)? {
        if sources.insert(key.to_lowercase(), (key, Source::Bytes(bytes))).is_some() { conflicts += 1; }
    }
    if sources.is_empty(){return Ok(Vec::new());}
    let mut manifest=Manifest::new();
    for (key,_) in sources.values(){
        check()?;
        if !allowed(Path::new(key)){return Err("资源路径无效".into());}
        let dest=dir.join(key);
        guard_path(&dest)?;
        if dest.exists(){write_bytes(&backup.join("original").join(key),&fs::read(&dest).map_err(io_error)?)?;}
        manifest.insert(key.clone(),dest.is_file());
    }
    // The journal precedes the first overlay, so even an interrupted write is reversible.
    write_json_atomic(&file,&json!(manifest))?;
    let result=sources.into_values().try_for_each(|(key,source)| {
        check()?;
        let dest=dir.join(key);
        match source {
            Source::File(p)=>{guard_path(&p)?; write_bytes(&dest,&fs::read(&p).map_err(io_error)?)},
            Source::Bytes(bytes)=>write_bytes(&dest,&bytes),
        }
    });
    if let Err(error)=result {restore(dir,backup,&manifest)?;fs::remove_file(file).map_err(io_error)?;return Err(error);}
    Ok(if conflicts==0 {vec![]}else{vec![format!("{conflicts} 处资源冲突，按文件夹名称排序后者优先，字体最后应用")]})
}

