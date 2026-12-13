// One opaque ID per tab. The snapshot lives only in the authenticated local
// server. Never write the prompt, criteria, file names or bytes to Web Storage.
function tabDrafts(api, renderStatus) {
  const idKey="ca.tab";
  let tab=sessionStorage.getItem(idKey)||crypto.randomUUID();
  sessionStorage.setItem(idKey,tab);
  let revision=null, stored="null", timer, saving=false, next=null, ready=false;
  let lastError="",lastUpdate=Date.now();
  const size=s=>new TextEncoder().encode(s).length;
  const validId=value=>typeof value==="string"&&/^[\da-f-]{36}$/i.test(value);
  const freshTab=()=>{
    tab=crypto.randomUUID();sessionStorage.setItem(idKey,tab);
    revision=null;stored="null";
  };
  async function load(){
    const item=await api("draft.get",{tab});
    if(!item)return null;
    if(!validId(item.revision)||item.state?.version!==1||!Array.isArray(item.state.entries))throw Error("无法恢复本页输入，请在新的标签页打开工作台。");
    revision=item.revision;stored=JSON.stringify(item.state);
    return item.state;
  }
  function status(msg,warn=false){lastError=warn?msg:"";renderStatus(msg,warn);}
  async function save(){
    clearTimeout(timer);
    if(saving||!next)return;
    const data=next;next=null;
    if(data===stored&&(!revision||Date.now()-lastUpdate<3600000)){
      status(revision?"草稿已存":"");
      return;
    }
    saving=true;
    try{
      if(size(data)>1536*1024)throw Error("draft_capacity");
      const update=async()=>api("draft.save",{tab,revision,state:JSON.parse(data)});
      let saved;
      try{saved=await update();}
      catch(e){
        if(!String(e).includes("draft_changed"))throw e;
        // A duplicated or restored tab has its own local edits. Leave the
        // other owner's snapshot intact, even for an empty local draft.
        freshTab();
        saved=data==="null"?null:await update();
      }
      revision=saved?.revision||null;stored=data;lastUpdate=Date.now();
      status(revision?"草稿已存":"");
    }catch(e){
      status(String(e).includes("draft_capacity")?"草稿较大，未保存":"草稿未保存",true);
    }finally{
      saving=false;
      if(next)void save();
    }
  }
  function change(state,immediate=false){
    if(!ready)return;
    const data=JSON.stringify(state);
    if(!immediate&&next===data)return;
    if(!saving&&stored===data&&(!revision||Date.now()-lastUpdate<3600000)){
      clearTimeout(timer);next=null;
      status(revision?"草稿已存":"");
      return;
    }
    next=data;
    if(!lastError)renderStatus("正在保存",false);
    clearTimeout(timer);
    if(immediate)void save();
    else timer=setTimeout(save,220);
  }
  return {load,change,enable(){ready=true;},pending:()=>!!(saving||next||lastError)};
}
