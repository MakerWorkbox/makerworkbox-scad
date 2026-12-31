# Maker Workbox Desktop preview

Maker Workbox Desktop opens in **Builder**. Start with a SCAD file, a model from GitHub or a built-in part. Use **SCAD** to edit source files, **Planner** to arrange bins, and **Export** to review queued copies of parts in the project.

Select **Gridfinity bins** or **HF bins** to start a bin. Each project keeps a separate design and matching label for each system. The **SBC cases** card opens a local enclosure designer. Change the dimensions, dividers, or mounting features. Drag to orbit, right-drag to pan, scroll to zoom, and select two points to measure the distance.

Use the compass in the upper-right corner of a 3D view. Drag the disc to orbit or select an axis tip to face that side. **Home** restores the default angle and fits the model. **Reverse view** turns around the model or switches between top and bottom. **Ground grid** toggles the grid. Select the cube for **View options** to change projection, shading, axes, or direction. Select **Fit to view** to recenter without changing direction.

While SCAD recalculates a part, the last successful preview stays visible. You can still pan, zoom, and orbit. The camera stays where you left it when the new model appears. If a large change takes the part outside the view, select **Fit to view**.

Select **Snap** under the compass, **View options > Snapping**, or **Snapping** under **Tool pockets**. The views share these settings.

- **Grid snap** sets the spacing for drags and sketches. Choose a distance in millimeters or **Auto** to follow the zoom level. At low zoom, the view shows only major grid lines. You can hide the grid and keep snapping on.
- **Shape snap** aligns a pocket with the bin center, a wall, or another pocket. Pocket edges include clearance. Adjacent cuts can touch, so check the space between them if you need a divider. When you drag the depth handle, it can match another pocket's depth. In SCAD, shape snap uses sketch points and the bounds of separate solids. Measurements use the surface you click or a nearby feature. Grid spacing never rounds a measurement.
- Hold **Shift** for fine movement without shape snap. Turn off both options to drag freely. You can always type exact dimensions. In Planner, bin placement and resizing follow the drawer's cell spacing.

Select a cell in **Dimensions** to set width and depth together. Change the height separately. Use **Interior** for dividers and the finger scoop, **Label shelf** for label options, and **Base and rim** for stacking and mounting. To try the website example, select **Presets** and then **2 × 1 · Snap label**.

Select **Export** on the toolbar to save the solid as STL or single-material 3MF. Check the result in your slicer before printing.

In **Cases**, select **Stacking tool case** for a solid stacking lid and bin retainers. The preset uses clip latches below 9 U total height and draw latches at 9 U or more. Cases at least two cells deep also get side stacking clips. You can change the hardware after applying the preset.

## Use a desktop model library

In the **Builder** model library, choose **Open > Models folder**. Put your top-level `.scad` files there. Keep any relative dependencies in subfolders. Return to **Builder** and select a file under **My models**. Choose **Open > Refresh models** to rescan the folder.

On Windows the folder is `%LOCALAPPDATA%\MakerWorkbox\Models`. All desktop projects for your Windows account share it. Files stay on this computer. Selecting a model opens it in Builder. Saving a design leaves the source file unchanged.

## Work with projects

Use **File > Save** (Ctrl+S) to save an editable `.mwb` project. Use **Save as** (Ctrl+Shift+S) for another copy. Open a project with Ctrl+O or select **File > Recent**. To open a project from Windows Explorer, choose **Open with** and select Maker Workbox Desktop. After an interruption, check Builder for recovery copies and save the one you want to keep.

Press Ctrl+K to find a workspace, command, or property group. For example, search for `puzzle` and press Enter to open **Joints and edges** in **Planner** under **Baseplate**. In Bins, turn on **Cutaway** to check the interior without changing the exported model.

### Continue a web project on desktop

1. In the web app, open **Projects** and select **Continue in desktop** for a saved design.
2. In the desktop app, select **File > Import from web**. Open the downloaded JSON file, choose a web backup, or paste a design link.
3. Review any skipped settings and select **Open as new project**. Check the dimensions and save the project as an `.mwb` file.

The import creates a separate copy. Browser print queues, cases, and enclosures stay in the browser. A project can include one panel plan and one linear plan.

Select the printer on the toolbar. The default is **Bambu Lab H3C**. Choose a model, adjust its settings, and select **Apply**. Select the printer name to edit or remove it. The fit check compares the model bounds with the nominal build volume at 0° and 90°. Check margins, supports, and other orientations in your slicer. The preferred slicer is saved with the project.

In **Planner**, select **Bins** to arrange a drawer or **Baseplate** to fit and split its baseplate for printing. Use **Manage** in **Bins** to create, duplicate, rename or delete a drawer. Select a drawer in **Cabinet** to switch layouts. Each drawer keeps its bins, baseplate, case and case interior. **Save project** saves the whole cabinet. The printer, label library, bin designer and queue are shared.

Use **Planner > Manage** to import or export the active layout as CSV. Start with [bins.csv](examples/bins.csv). Enter width and depth in cells. For an HF half bin, use `width=1` and `depth=0.5` to split the long edge. Gridfinity supports half cells on both axes. Use `height_u` for Gridfinity or `height_mm` for HF. Leave `x`, `y` and `section` blank for automatic placement. Gridfinity rows without positions follow the drawer’s **Half grid** settings. For example, 1.5-cell-wide bins start two cells apart until you enable **X**. For fixed positions, use one bin per row, starting at (1, 1) in each section (Main, Left or Right). Import replaces the active layout’s bins after confirmation. Undo restores them.

Use **Labels > Library** to append or export labels as CSV. Start with [labels.csv](examples/labels.csv). Use `multicolor` for a flush inlay, `raised` or `recessed`. Choose **Multicolor** in the bin editor to preview the inlay. Use **Add to queue** and export 3MF to keep the marking color.

Save spreadsheets as UTF-8 CSV with commas. Keep the exported `settings` column to preserve details such as pockets and fonts. Remove it for new designs that use defaults.

For the **Storehouse 64811**, open **Planner > Layout > Layout system**. Choose **HF small · 64811 · New** for 49.25 mm bins or **HF small · 64811 · Old** for 46.25 mm bins. The 3 × 6 grid starts with three double bins on the left and twelve singles on the right. The handle is at the bottom. **Clear layout** empties the case. **Load 15 bins** restores the original arrangement.

To design a bin for this case, choose the matching **HF medium** height in **Bins**. Planner turns it 90° when you place it. A 2 × 1 bin fills two rows in one column. Check the fit in your case before printing the full set.

For a small or medium HF organizer, select **Planner > Layout > Add two half bins**. This fills one empty cell with two independent bins. To choose a cell, turn on **Half bins** and click the cell. The split follows the long edge, including in rotated corners. Click the empty half of a partly filled cell to add a single bin. Drag across multiple steps to draw a larger bin.

Select a whole 1 × 1 bin and choose **Split into two half bins** to keep its name and labels on the first half. For a standard snap label holder, set **Case fit and walls > Walls and dividers (mm)** to 0.85 mm or less before splitting. **Add current pair** copies the current half bin and its artwork to both halves. Undo removes the pair together. HF large uses whole cells.

To extend a bin, select any occupied cell in **Layout** or **3D**, then choose **Edit cells**. Drag across empty cells to add them or across filled cells to erase them. Join cells along their edges. Select **Apply footprint** to keep the shape. To start from scratch, choose **Custom bin** and finish with **Create bin**. **Undo** and **Redo** step through your strokes until you apply or cancel. Press **Esc** to discard the draft.

Custom shapes make one open compartment. Gridfinity supports up to 7 × 7 cells, including 21 mm steps with **Half grid**. HF uses whole cells and standard walls, including across the front sections. Remove dividers, pockets, scoops, label holders and fasteners before making a custom shape. If a shape won't fit, the original bin stays in place.

Drag any occupied cell of a custom bin to move the whole shape. Every cell must fit at its new location. The two front sections have rotated cells. If the footprint won't fit, use **Edit cells** to redraw it.

Desktop reads project versions 1 through 28 and saves the version required by the project contents. Use **Save as** to keep a copy for older builds. The 64811 layout and its custom footprints require version 28. Custom Gridfinity footprints require version 27. Half-grid settings and blocked drawer cells require version 26. SCAD parts and linked queue items require version 25. Placed bin labels require version 24. HF walls thinner than 1 mm and custom floors require version 23. Custom HF footprints require version 22. Half-depth HF bins require version 21. Named or multiple drawers require version 20. Individual bin labels require version 19. Side shelves, front HF shelves and repeated Gridfinity snap slots require version 18. Half-size bins, half-cell placements and tool pockets require version 17. Explicit part-to-stock assignments require version 16. Projects with both cut plans, an SBC enclosure, a second bin system, an inline bin label, reserved edges, or a custom grid origin require version 15. The label library uses version 10. Editing a socket, negative volume, or spacer adds accessory settings and uses version 11.

## Leave space for drawer hardware

1. In **Planner**, choose **Gridfinity drawer** and set the inside dimensions.
2. On the **Layout** tab, select **Block cells**. Select empty whole cells to block them. Select a crossed cell again to unblock it. Press Esc when done.
3. Check the layout in **Split**. Crosses mark the same cells in the plan and the 3D view. Half-cell bins also stay clear of blocked cells.

Each drawer keeps its own blocked cells. Clear them before fitting the grid to bins, switching systems, using a baseplate or building a case. Blocking a cell changes bin placement only. It doesn't cut a hole in a baseplate.

## Place bin labels

1. In **Bins**, choose **Snap labels** or **Adhesive labels** under **Label shelf**.
2. Choose **Back**, **Front**, **Left** or **Right** under **Wall**. Use **Position** to align the shelf along that wall.
3. For separate Gridfinity snap labels, add columns along the front or back wall, or rows along a side wall. Set **Slots** to **Each column** or **Each row**. Each slot needs at least 1 U. Choose **Shared** for one label across the dividers.
4. For HF bins, use **Layout** to choose a shared label, a label for each row or column, or one per compartment.
5. Select **Make a label with this bin**. Enter the text or choose a symbol to repeat on every slot.
6. To give each slot its own design, select **Customize each label**. Choose a row or column from the list, or use the arrows. Edit the text, symbols, and print surface for that slot. Columns run left to right and rows run front to back.
7. Select **Add to queue** to include the bin and its labels. Each active slot needs text or a symbol. Direct bin export saves only the bin.

Clear **Customize each label** to use the shared design again. Your individual designs stay in the project. Reducing the number of slots hides the extra designs until you restore those slots.

## Make a tool bin

1. Open **Bins** and choose Gridfinity or an HF organizer under **System**. Set the bin dimensions.
2. Turn on **Solid bin with tool pockets**. This replaces the compartments, scoop and label shelf. Use **Undo** to restore the previous design.
3. Select **Add pocket** for a rectangle, ellipse or capsule. To import a shape, choose one of these options.
   - **SVG…** imports one closed contour. Set the file dimensions in millimeters. Omit holes, text and linked images.
   - **SCAD…** renders the file with its default parameters. Use a 2D outline or a 3D model with one continuous top silhouette and no holes. Set the recess depth separately.
   - **Photo…** opens a PNG, JPEG or WebP image. Take the photo directly overhead with a ruler beside the tool in the same plane. Enter the **Reference** length in millimeters and click both endpoints. With **Detect edges**, click inside the tool on a plain background. Adjust **Threshold** and click again, or choose **Trace by hand**. Check the measured size and select **Use outline**. Two-point calibration sets the scale only. It cannot correct an angled photo.
4. Drag the pocket in the 3D view. Use **X** or **Y** to move along one axis and **Z** to change depth. Press **Esc** to cancel a drag. Hold **Alt** while dragging to orbit over a pocket. To select overlapping shapes, use the pocket list.
5. Set the width, length, rotation and clearance for each pocket. Positive X moves right and positive Y moves toward the back. Overlap pockets at different depths to make a stepped recess.
6. Select **Save tool…** for one pocket or **Save all…** for the set. In another solid bin, select **Load tools…** to append a saved profile. Check the preview before exporting. Invalid edits stay pending and do not change the printable model.

In **Planner**, use **Half grid** above the layout. Select **X** for 21 mm width steps, **Y** for 21 mm depth steps or both for a 21 × 21 mm grid. An unselected axis uses 42 mm steps. Draw, move or resize bins on this grid. Switching the spacing leaves existing bins in place. Each drawer remembers its settings. To move a bin from a side edge strip, enable **X**. For a front or back strip, enable **Y**.

In the standalone bin designer, select **0.5 × 1**, **1 × 0.5** or **0.5 × 0.5** under **Dimensions**. Fractional bins and bins offset by half a cell use 21 × 21 mm feet. Keep bins off shaded edge strips when syncing with a GridClick baseplate.

## Customize SCAD models

1. In **Builder**, select **Open > SCAD file** to customize a local file. To work on the source first, choose **New SCAD file** or **Open SCAD file**.
2. In **SCAD**, choose **Build model**. Builder uses the pinned file or, if none is pinned, the active file. It includes unsaved edits, reachable dependencies and the current parameter values. Files without parameters also work.
3. In **Builder**, change the parameters to update the preview. Choose **Edit SCAD** to apply the values to the matching source or open an editable copy. If you change the source, choose **Build model** again. Review the changes before replacing a part or adding another one.
4. Save the project in **Builder** to keep the model files and settings together. Reopen the project to work offline. Choose **Models** to switch parts. Changing tabs alone leaves the parts unchanged.
5. Select **Add to queue**. Open **Export** to set quantities and check the plates. After editing a part, select **Review update** and compare the sizes. Select **Update queued copy** to keep the quantity and replace the shape. Removing the source part leaves its queued copies printable.

### Import a public GitHub model

In **Builder**, select **GitHub** and paste a link to a public `.scad` file. For a branch or tag, select **Find commit**. Check the file and commit, then select **Import**. For branch names that include a slash, press **Y** on the GitHub file page and copy the permanent link.

Keep relative dependencies with the model. Builder follows literal file references. For dynamic paths, nested repositories or missing libraries, prepare the files locally and open the folder in **SCAD**. Builder reports a dependency cycle if two files import each other.

### Save settings separately

Choose **Model > Save design as** for a `.mwdesign` file. It stores parameter values and file fingerprints. Keep the source files separately. To reconnect the files, choose **Open > Saved design** in the model library. For a GitHub design, use the pinned revision or a matching local checkout.

## Design a label with a bin or case

- In **Bins**, select **Snap labels** and turn on **Make a label with this bin**. Enter text or select a symbol. **Add to queue** includes the matching label for each socket. Direct export saves the bin alone.
- In **Cases**, enable **Slide-in label**. Select **Hardware** or **Fastener symbol** to create a fitted nameplate. Select **Inspect** to review it or **Edit in Labels** to open the full editor.

## Make a label and check its fit

1. Open **Labels** and create or select a label. Use **Library** to import or save JSON backups. Choose **Current label**, **Checked**, or **All labels**. Set **Print surface** to override the saved designs for preview, export, and queued copies. Choose **Saved surfaces** to use each design's own setting.
2. For flush markings, use **Export > 3MF** and check the material assignments and prime tower. For a single embossed or recessed label, use **Export > STL**. The STL contains one copy even when the quantity is higher.
3. Set **Gap** to space labels on exported plates. This setting stays on this computer. The print queue repacks copies at 4 mm spacing.
4. Select **Sockets & test fits**. Set **Width** to match the label in Gridfinity units. A 1 U label is 36 mm wide. Print a socket test fit and check the latch before printing a batch. Use the negative volume as a subtraction tool in CAD. If the label sits loosely, try **Label spacer** and set **Thickness** to one printable layer.
5. Select **Open in slicer**, choose an app and save the 3MF locally. Desktop looks in standard installation folders. If the app is missing, open the saved file manually. The slicer can use its own online services.

## Design an HF bin

1. In **Bins**, open **System** and choose the case. HF medium uses a height of 49.25 mm for the new revision and 46.25 mm for the old revision. HF large uses 94 mm. Select the same HF case to resume its design. Choosing another HF case starts a fresh HF bin. Select **Undo** to restore the previous design.
2. Set the footprint and compartment counts. Select a label type and choose whether to share the shelf or repeat it by row, column, or compartment.
3. Expand **Case fit and walls** to adjust pitch, clearance, wall and floor thickness, and rim dimensions. Walls can be 0.8–2.4 mm and the floor 1–2.4 mm. Check the fit of one bin before printing a batch.
4. Select **Add to queue** to include the design alongside other HF or Gridfinity bins.

## Plan an HF case

1. Open **Planner** and select your case under **Layout system**. If a layout already contains bins, save a copy before you select **Clear layout**.
2. Use the 10 × 4 grid and the two 2 × 2 front corners beside the handle. If an older layout extends beyond the grid, select **Repack into HF case**. If the bins don’t fit, the original layout stays intact.
3. In **3D**, select a cell to add a bin or select a bin to edit it. Choose **Move**, then select its new back-left cell. In **Split** or **Layout**, drag across empty cells in the grid to draw a bin. Move a bin beside the handle to turn it 90° without changing its print dimensions. **Swap cell counts** changes the bin dimensions because HF cells have different widths and depths.
4. Select **3D** to inspect the fit. Select **Add to queue** to add all bins to the current queue.

## Plan a Gridfinity drawer

1. Select **Planner** and enter the inside width and depth in millimeters. Set the height for new bins and select **Apply size**. Under **Extra edge strips (21 mm)**, select any combination of edges. The shaded border reserves space around the 42 mm bin grid.
2. In **3D**, select an empty cell to add a bin. To move a bin, select it, choose **Move**, then select its new back-left cell. In **Split** or **Layout**, drag across empty cells to draw a bin. Drag a bin to move it, or drop it on another rectangular bin of the same size to swap their positions. Select a rectangular bin and drag an edge dot to resize it. Press **Esc** to cancel a drag. Names identify bins in the plan and do not create printed labels.
3. To customize a bin, select **Copy to bin designer**. After editing, return to **Planner**, select the original bin, and choose **Replace with current bin**. To add a separate copy, select **Add current**.
4. Select **Fit grid to bins** to change the drawer dimensions to a suggested grid of up to 12 × 12 cells. The suggestions keep bin settings and orientations. Use **Undo** to restore the measured dimensions.
5. Select **3D** to inspect the bins. Select **Add to queue** to add the entire layout to the existing print queue. Select **Save as** to keep the drawer and queue in one project.

## Match a drawer and baseplate

In **Planner**, switch between **Bins** and **Baseplate** for a Gridfinity drawer. Apply pending dimensions first. New drawers share their size, alignment and borders with the plate. Changes to either view update both together when they fit. **Undo** restores both. Parts already in the print queue keep their original dimensions.

If the saved dimensions differ or a smaller plate would displace a bin, Planner keeps the two sizes separate. Choose **Use drawer size** in **Baseplate** or **Use baseplate size** in **Bins** to match them. The plate has solid 21 mm borders. Move bins off the edge strips and clear blocked cells before matching sizes. HF organizers and case interiors use their own layouts.

## Design an SBC enclosure

Select **SBC cases** and choose a board and output. Add expansion layers for clearance and optional port openings. Use the open assembly for inspection. Choose the base, lid, or both halves to export or queue a print.

Open **SBC cases** and select **Download** to get the pinned SBC Case Builder and SBC Model Framework revisions from GitHub (about 35 MiB). Desktop verifies the library before saving it in local app data for offline use. To use an existing library, select **Choose boards.zip…** or set `MWB_SBC_ARCHIVE` to its path. Projects store design settings separately from the library.

## Plan linear and panel cuts

Use [Cutlist](https://makerworkbox.com/cut-optimizer/) for new plans. If an older project includes cut plans, choose **File > Open saved cut plans**. Select **Linear** or **Panel** on the toolbar. Use **Parts** and **Stock** to edit the list, and **Setup** for units, blade kerf, trim and cutting options. Each plan keeps its own settings. To include an example in the project, select **Add to project** or edit the example.

In **Parts**, select **+** beside a stock group to add a part. Click a cell to edit it. Press Enter or Tab to apply the value, or Esc to cancel. Drag a part number to another stock heading or use the **Stock** dropdown below the list. The part inherits the material and thickness from its stock. Linear parts also inherit the profile width. For panels, select the grain icon to choose length, width, or either direction.

Older plans and imported lists group parts automatically when exactly one stock row matches. Use **Choose stock** to resolve missing or ambiguous matches. Reassign linked parts before removing their stock. To add more of the same stock, increase **Qty**. **Duplicate** creates a separate stock row and keeps assigned parts with the original. Save an `.mwb` file or export **Linked plan JSON** to keep explicit assignments. **Web JSON without links** keeps material and dimensions and lets the web optimizer match stock.

Select **Print both** to save a single HTML report with stock quantities, diagrams, cut sequences and offcuts for both plans. Open the file and select **Print or save as PDF**. JSON exports apply to the active plan. **Setup > Remove plan** removes just that plan.

## Prepare a print queue

1. Select **Add to queue** to capture the current bin design. Later edits leave the queued copy unchanged. Adding an identical design increases its quantity.
2. Open **Export** and set the number of copies. A batch can contain up to 576 bins. Select a printer or use the default 330 × 320 × 325 mm build volume.
3. Review each plate with **Previous** and **Next**. The queue reserves 4 mm between bins and 5 mm at each edge. The X2D preset reserves 25.5 mm on the left.
4. Select **Export > 3MF · All plates** for a project of up to 36 plates with separate bin instances and a generic PLA profile. Select **Export > 3MF · Current plate** to preserve part and material assignments on one plate. Use **Export > ZIP · Separate files** for individual designs and a copy list, even if the bins exceed the usable bed. Check the printer, filament, orientation, placement, and clearances in your slicer. OrcaSlicer can recenter the group on each plate.
5. Select **Save as** to keep the current bin, printer, and queue together. The app recalculates placement when you reopen the project.

Select **Builder**, **Planner**, or **SCAD** to change tools. With a workbench tab focused, use Left and Right to switch tabs. Home and End open the first and last tabs. Use the gear in the title bar to open **Settings**. Under **Appearance**, choose **System**, **Light**, or **Dark**.

Choose **SCAD** or launch with `--scad`. The File menu now acts on SCAD files. For standalone SCAD, run `cargo run --locked -p makerworkbox-scad-native` from the SCAD checkout. Pass a project folder or a script after `--` to open it directly. The standalone app keeps its own preferences and recent projects.

## Run a downloaded build

Extract the archive before starting Maker Workbox. Download updates from [GitHub Releases](https://github.com/MakerWorkbox/makerworkbox-scad/releases). Choose the release named Maker Workbox Desktop.

- Windows x64 requires the [Visual C++ runtime](https://aka.ms/vs/17/release/vc_redist.x64.exe). The executable is unsigned.
- Linux x64 requires X11 or XWayland, libxkbcommon-x11 and a Vulkan driver. On Ubuntu, install the keyboard library with `sudo apt install libxkbcommon-x11-0`.
- On macOS 12 or later, choose the archive for Intel or Apple silicon. The app is ad hoc signed and unnotarized. If macOS blocks it, try opening it once, then choose **Open Anyway** in **System Settings > Privacy & Security**.

Linux and macOS builds are experimental.

## Build on Windows

1. Install the build prerequisites in the [SCAD guide](../README.md).
2. Run these commands from this directory. The first build needs network access to fetch dependencies and the Manifold source.

```powershell
. ../tools/env.ps1
cargo build --locked
cargo test --locked
cargo test --locked --manifest-path customizer-runtime/Cargo.toml
cargo clippy --locked --all-targets --no-deps -- -D warnings
cargo run --locked
```

## Work with an MCP client

Configure your local MCP client to start the desktop executable over standard input and output. Use `--mcp` for a scratch bin or `--mcp --cuts` for a scratch cabinet project. Each session opens a new window and exposes tools for the starting tab only. Ordinary launches leave MCP off.

The client can read and edit the scratch design and receive images of the work area. Check where your client sends data before using it with private work. Select **Disconnect MCP** to stop access. Saving or opening a project, selecting a cut project to import, or leaving the starting tab ends access. The client can't select files or export them.

### Bins

Opening the printer dialog pauses MCP requests. Cancel to resume access. Applying printer settings or leaving **Bins** disconnects MCP.

1. Call `inspect_bin` and read the bin and revision.
2. Call `edit_bin` with the complete bin and that revision. For example, set `width` and `columns` to 3.
3. Call `inspect_bin` until the returned revision is ready. Stop after 10 seconds if rendering fails.
4. Call `screenshot` with that revision to see the workbench. Call `undo` with the current revision to revert the latest edit, including a manual change.

Run `node verify-mcp.mjs` after building to exercise the protocol in a fresh window. The test writes the cropped viewport to `target/agent-bin.png`.

### Cuts

1. Call `inspect_cuts`. Read `revision`, `cuts.job`, and `cuts.plan`. Dimensions are in millimeters, even when the UI displays inches.
2. Call `edit_cuts` with the revision and the complete job. Omit `choice` to use the first plan. Check `cuts.plan.unplaced` for parts that didn't fit.
3. Call `view_cut` with the current revision, `page`, and optional `step`. All indexes start at zero. For example, use `page: 1` and `step: 0` to highlight the first cut on the second sheet. Changing the view preserves the revision and undo history.
4. Call `inspect_cuts` until `ready` is true. Stop after 10 seconds. Call `screenshot` with that revision to capture the plan. To revert the latest design edit, call `undo` with the current revision.

Run `node verify-mcp.mjs --cuts` after building. The test saves the plan image to `target/agent-cuts.png`.

## Verify the default fixture

Run the following commands from this directory with a new output folder.

```powershell
$folder = "target/smoke-$([guid]::NewGuid())"
cargo run --locked -- --smoke $folder
./verify-bin.ps1 $folder
```

Inspect `bin.png` and reopen `bin.mwb`. The verifier checks the 3MF package, units, object count, dimensions, face count, directed edges, and material count.

For the eight-bin fixture, add `--queue` to the smoke command and `-Queue` to the verifier command. Run `./verify-plates.ps1 $folder` to check both plates in `plates.3mf` and the copy list in `parts.zip`. To check relative placement after a slicer export, pass the re-exported files to the verifier with `-RoundTrip`.

The initial Windows comparison used a 2 × 3 × 4 U bin with no dividers or mounting features. Both the web WASM generator and native engine produced 6,800 triangles with bounds of 83.5 × 125.5 × 31.74 mm.
