#!/usr/bin/env python3
"""cobie-workbook.py FILE.xlsx — write the small COBie workbook the import tests read.

A made-up pumping station with the sheets and the column names of COBie 2.4
(the columns the import reads and some it does not), as cells of text."""
import sys, zipfile
from xml.sax.saxutils import escape

SHEETS = [
    ("Contact", [["Email", "CreatedBy", "CreatedOn", "Category", "Company", "Phone"],
                 ["sales@pumps.example", "n/a", "2026-03-01T00:00:00", "Manufacturer", "Example Pumps", "n/a"],
                 ["info@panels.example", "n/a", "2026-03-01T00:00:00", "Manufacturer", "Example Panels", "n/a"]]),
    ("Facility", [["Name", "CreatedBy", "CreatedOn", "Category", "ProjectName", "SiteName", "Description"],
                  ["PS1", "n/a", "2026-03-01T00:00:00", "n/a", "Waterworks extension", "Waterworks", "Pumping station 1"]]),
    ("Floor", [["Name", "CreatedBy", "CreatedOn", "Category", "Description", "Elevation"],
               ["Ground", "n/a", "2026-03-01T00:00:00", "Floor", "Ground floor", "0"]]),
    ("Space", [["Name", "CreatedBy", "CreatedOn", "Category", "FloorName", "Description"],
               ["R01", "n/a", "2026-03-01T00:00:00", "n/a", "Ground", "Pump hall"],
               ["R02", "n/a", "2026-03-01T00:00:00", "n/a", "Ground", "Switch room"]]),
    ("Type", [["Name", "CreatedBy", "CreatedOn", "Category", "Description", "AssetType", "Manufacturer", "ModelNumber", "WarrantyDurationParts"],
              ["Feed pump", "n/a", "2026-03-01T00:00:00", "Pumps", "Vertical feed pump", "Fixed", "sales@pumps.example", "FP-64", "24"],
              ["Low-voltage panel", "n/a", "2026-03-01T00:00:00", "Panels", "Low-voltage panel", "Fixed", "info@panels.example", "LV-400", "n/a"]]),
    ("Component", [["Name", "CreatedBy", "CreatedOn", "TypeName", "Space", "Description", "SerialNumber", "InstallationDate", "WarrantyStartDate", "TagNumber"],
                   ["P-101", "n/a", "2026-03-01T00:00:00", "Feed pump", "R01", "Feed pump 1", "4711", "2026-02-02", "2026-03-01", "T-101"],
                   ["P-102", "n/a", "2026-03-01T00:00:00", "Feed pump", "R01", "Feed pump 2", "4712", "2026-02-02", "2026-03-01", "T-102"],
                   ["E-1", "n/a", "2026-03-01T00:00:00", "Low-voltage panel", "R02,R01", "Main panel", "n/a", "n/a", "n/a", "n/a"]]),
]


def main():
    ns = "http://schemas.openxmlformats.org/"
    rel = ns + "officeDocument/2006/relationships"
    parts = {}
    n = range(1, len(SHEETS) + 1)
    parts["[Content_Types].xml"] = '<Types xmlns="%spackage/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>%s</Types>' % (
        ns, "".join('<Override PartName="/xl/worksheets/sheet%d.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>' % i for i in n))
    parts["_rels/.rels"] = '<Relationships xmlns="%spackage/2006/relationships"><Relationship Id="rId1" Type="%s/officeDocument" Target="xl/workbook.xml"/></Relationships>' % (ns, rel)
    parts["xl/workbook.xml"] = '<workbook xmlns="%sspreadsheetml/2006/main" xmlns:r="%s"><sheets>%s</sheets></workbook>' % (
        ns, rel, "".join('<sheet name="%s" sheetId="%d" r:id="rId%d"/>' % (SHEETS[i - 1][0], i, i) for i in n))
    parts["xl/_rels/workbook.xml.rels"] = '<Relationships xmlns="%spackage/2006/relationships">%s</Relationships>' % (
        ns, "".join('<Relationship Id="rId%d" Type="%s/worksheet" Target="worksheets/sheet%d.xml"/>' % (i, rel, i) for i in n))
    for i in n:
        rows = "".join('<row r="%d">%s</row>' % (r, "".join('<c r="%s%d" t="inlineStr"><is><t>%s</t></is></c>' % (chr(65 + c), r, escape(v)) for c, v in enumerate(cells)))
                       for r, cells in enumerate(SHEETS[i - 1][1], 1))
        parts["xl/worksheets/sheet%d.xml" % i] = '<worksheet xmlns="%sspreadsheetml/2006/main"><sheetData>%s</sheetData></worksheet>' % (ns, rows)
    with zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED) as z:
        for name, text in parts.items():
            z.writestr(zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0)), '<?xml version="1.0" encoding="UTF-8"?>' + text, zipfile.ZIP_DEFLATED)


main()
