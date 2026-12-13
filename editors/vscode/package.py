"""Build a VSIX from the local extension without npm or a marketplace connection."""
import argparse
import json
from pathlib import Path
from xml.etree import ElementTree as ET
from zipfile import ZipFile, ZIP_DEFLATED, ZipInfo

base = Path(__file__).resolve().parent
meta = json.loads((base / "package.json").read_text(encoding="utf-8"))
parser = argparse.ArgumentParser()
parser.add_argument("output", type=Path)
args = parser.parse_args()
root = ET.Element("PackageManifest", {"xmlns":"http://schemas.microsoft.com/developer/vsx-schema/2011","Version":"2.0.0"})
metadata = ET.SubElement(root, "Metadata")
ET.SubElement(metadata, "Identity", {"Language":"en-US","Id":meta["name"],"Version":meta["version"],"Publisher":meta["publisher"]})
for tag, value in [("DisplayName", meta["displayName"]), ("Description", meta["description"]), ("Categories","Other"), ("Tags","coding,agent")]:
    ET.SubElement(metadata, tag).text = value
props=ET.SubElement(metadata,"Properties")
ET.SubElement(props,"Property",{"Id":"Microsoft.VisualStudio.Code.Engine","Value":meta["engines"]["vscode"]})
ET.SubElement(ET.SubElement(root, "Installation"), "InstallationTarget", {"Id":"Microsoft.VisualStudio.Code"})
ET.SubElement(root,"Dependencies")
assets=ET.SubElement(root,"Assets")
ET.SubElement(assets, "Asset", {"Type":"Microsoft.VisualStudio.Code.Manifest","Path":"extension/package.json","Addressable":"true"})
for role,file in (("Details","README.md"),("License","LICENSE.txt")):
    ET.SubElement(assets,"Asset",{"Type":"Microsoft.VisualStudio.Services.Content."+role,"Path":"extension/"+file,"Addressable":"true"})
types=ET.Element("Types",{"xmlns":"http://schemas.openxmlformats.org/package/2006/content-types"})
for ext, mime in [("json","application/json"),("js","application/javascript"),("vsixmanifest","text/xml"),("txt","text/plain"),("md","text/markdown")]:
    ET.SubElement(types,"Default",{"Extension":ext,"ContentType":mime})
args.output.parent.mkdir(parents=True,exist_ok=True)
with ZipFile(args.output,"x",ZIP_DEFLATED) as archive:
    def add(name,data):
        entry=ZipInfo(name,date_time=(2025,1,1,0,0,0))
        entry.compress_type=ZIP_DEFLATED
        entry.external_attr=0o100644 << 16
        entry.create_system=3
        archive.writestr(entry,data)
    add("extension.vsixmanifest", ET.tostring(root,encoding="utf-8",xml_declaration=True))
    add("[Content_Types].xml", ET.tostring(types,encoding="utf-8",xml_declaration=True))
    for name in ("extension.js","history.js","client.js","package.json","package.nls.json","package.nls.zh-cn.json","README.md"):
        add("extension/"+name,(base/name).read_bytes())
    for name in ("LICENSE","NOTICE"):
        add("extension/"+name+".txt",(base.parents[1]/name).read_bytes())
print(args.output.resolve())

