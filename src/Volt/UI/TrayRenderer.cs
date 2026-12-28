using System.Drawing;
using System.Windows.Forms;

namespace Volt.UI;

internal sealed class TrayRenderer : ToolStripProfessionalRenderer
{
    internal TrayRenderer() : base(new Palette()) { RoundedEdges = false; }

    private sealed class Palette : ProfessionalColorTable
    {
        public override Color MenuItemSelected => Color.FromArgb(66,46,101);
        public override Color MenuItemBorder => MenuItemSelected;
        public override Color ToolStripDropDownBackground => Color.FromArgb(27,25,41);
        public override Color MenuBorder => Color.FromArgb(59,55,78);
        public override Color SeparatorDark => MenuBorder;
        public override Color SeparatorLight => MenuBorder;
    }
}
