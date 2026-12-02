function __editorCommand(method,args){
  __commit();const result=__rpc('editor.command',[method,args||[]]);
  if(result.context)__sync(result.context);return result.value;
}
Object.assign(EditorView.prototype,{
  setCurrentTrack(track){
    if(!(track instanceof Track)||track.parent?.data!==__project.data)throw new TypeError('A track in the current project is required');
    __editorCommand('track',[track.data.__rynthvId]);
  },
  setCurrentGroup(group){
    if(!(group instanceof Reference)||!(group.parent instanceof Track)||group.parent.parent?.data!==__project.data)throw new TypeError('A group reference in the current project is required');
    __editorCommand('group',[group.parent.data.__rynthvId,group.data.__rynthvId]);
  },
  getSupportedArticulations(){return __editorCommand('articulations');},
  setArticulation(name,enabled){
    const canonical=__articulations.find(v=>v.toLowerCase()===String(name).toLowerCase());
    if(!canonical)throw new Error('Unknown articulation: '+name);
    __editorCommand('articulation',[canonical,!!enabled]);
  },
  setSmartArticulation(enabled){__editorCommand('smart',[!!enabled]);},
  clearArticulations(){__editorCommand('clear');}
});
