using System;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.NetworkInformation;
using System.Reflection;
using System.Text;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Microsoft.Win32;

internal sealed class Desktop
{
    internal readonly Window Window;
    readonly DispatcherTimer timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
    readonly Stopwatch elapsed = new Stopwatch();
    Process host;
    string source, destination, saved, endReason;
    bool pairing, stopping;
    readonly string inbox = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "DropMesh", "Inbox");

    [STAThread]
    static void Main()
    {
        var app = new Application();
        app.Run(new Desktop().Window);
    }

    internal T Get<T>(string name) { return (T)Window.FindName(name); }
    void Show(string name, bool show) { Get<UIElement>(name).Visibility = show ? Visibility.Visible : Visibility.Collapsed; }
    void Text(string name, string value) { Get<TextBlock>(name).Text = value; }
    string Field(string name) { return Get<TextBox>(name).Text.Trim(); }
    void Click(string name, Action action) { Get<Button>(name).Click += delegate { action(); }; }

    internal Desktop()
    {
        using (var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("Host.xaml"))
            Window = (Window)XamlReader.Load(stream);
        Text("Device", Environment.MachineName);
        var address = Get<ComboBox>("Address");
        foreach (var adapter in NetworkInterface.GetAllNetworkInterfaces().Where(a => a.OperationalStatus == OperationalStatus.Up))
            foreach (var item in adapter.GetIPProperties().UnicastAddresses)
                if (Private(item.Address) && !address.Items.Contains(item.Address.ToString()))
                    address.Items.Add(item.Address.ToString());
        address.Items.Add("127.0.0.1");
        address.SelectedIndex = 0;
        var target = Get<TextBox>("Destination");
        target.TextChanged += delegate {
            var leaf = target.Text.Split('\\', '/').Last();
            Text("SaveHint", leaf.Length == 0 ? "Choose a filename." : leaf + "   ·   Existing files are kept");
        };
        target.Text = Path.Combine(inbox, "received.bin");
        target.Loaded += delegate { target.CaretIndex = target.Text.Length; target.ScrollToEnd(); };
        Click("Browse", delegate { Pick("File to share", "All files|*.*", SelectFile); });
        Click("PickCert", delegate { Pick("HTTPS certificate", "PEM certificate|*.pem;*.crt;*.cer|All files|*.*",
            path => Get<TextBox>("Certificate").Text = path); });
        Click("PickKey", delegate { Pick("Private key", "PEM private key|*.key;*.pem|All files|*.*",
            path => Get<TextBox>("KeyFile").Text = path); });
        Click("SaveAs", delegate {
            var dialog = new SaveFileDialog { Title = "Choose incoming file path", FileName = "received.bin",
                Filter = "All files|*.*", OverwritePrompt = false, AddExtension = false };
            if (dialog.ShowDialog(Window) == true) Get<TextBox>("Destination").Text = dialog.FileName;
        });
        var zone = Get<Grid>("DropZone");
        zone.DragOver += (s, e) => {
            e.Effects = e.Data.GetDataPresent(DataFormats.FileDrop) ? DragDropEffects.Copy : DragDropEffects.None;
            e.Handled = true;
        };
        zone.Drop += (s, e) => {
            var paths = e.Data.GetData(DataFormats.FileDrop) as string[];
            if (paths != null && paths.Length == 1) SelectFile(paths[0]);
            else Text("Status", "Drop one local file at a time.");
        };
        foreach (string name in new[] {"HostMode","SendMode","ReceiveMode"}) Get<RadioButton>(name).Checked += ModeChanged;
        Click("Search", Search);
        Click("Start", Start);
        Click("Stop", Stop);
        Click("Approve", () => Answer(true));
        Click("Decline", () => Answer(false));
        Click("Location", delegate {
            try { Process.Start("explorer.exe", "/select,\"" + saved + "\""); }
            catch (System.ComponentModel.Win32Exception) { Text("Status", "Open the destination folder in File Explorer."); }
        });
        timer.Tick += delegate { Countdown(); };
        Window.Closing += delegate { Stop(); };
    }

    static bool Private(IPAddress ip)
    {
        byte[] b = ip.GetAddressBytes();
        return b.Length == 4 && (b[0] == 10 || (b[0] == 192 && b[1] == 168) ||
            (b[0] == 172 && b[1] >= 16 && b[1] <= 31));
    }

    void Pick(string title, string filter, Action<string> selected)
    {
        var dialog = new OpenFileDialog { Title = title, Filter = filter };
        if (dialog.ShowDialog(Window) == true) selected(dialog.FileName);
    }

    internal void SelectFile(string path)
    {
        try {
            var file = new FileInfo(path);
            if (!file.Exists || file.Length > 1073741824) throw new IOException();
            source = file.FullName;
            Text("FileName", file.Name);
            Get<TextBlock>("FileName").ToolTip = source;
            Text("FileSize", file.Length.ToString("N0") + " bytes");
            Get<Button>("Browse").Content = "Change _file";
            Text("Status", "Only the device you approve can access the shared file.");
        } catch (Exception) {
            Text("Status", "Choose a readable local file up to 1 GiB. Your selection hasn’t changed.");
        }
    }

    static string LocalPath(string path)
    {
        if (path.Length < 4 || path[1] != ':' || (path[2] != '\\' && path[2] != '/') ||
            path.IndexOfAny(new[] { '"', '\r', '\n' }) >= 0 || path.IndexOf(':', 2) >= 0)
            throw new IOException("Choose an absolute file path on a local drive.");
        return Path.GetFullPath(path);
    }

    void State(string name, string color)
    {
        Text("State", name);
        Get<System.Windows.Shapes.Ellipse>("Dot").Fill = (Brush)new BrushConverter().ConvertFromString(color);
    }

    bool Joining { get { return Get<RadioButton>("HostMode").IsChecked != true; } }
    bool Sending { get { return Get<RadioButton>("SendMode").IsChecked == true; } }

    void ModeChanged(object sender, RoutedEventArgs args)
    {
        Show("Credentials", !Joining); Show("JoinFields", Joining);
        Show("Outgoing", !Joining || Sending); Show("Incoming", !Sending);
        Show("ReceiveInfo", Joining && !Sending);
        Get<Button>("Start").Content = Joining ? "_Join session" : "_Start session";
        if (!Joining) Get<PasswordBox>("InvitationKey").Clear();
        Text("Status", Joining ? "Find a host or enter its address and port." : "Only the device you approve can access the shared file.");
    }

    static ProcessStartInfo Companion(string arguments)
    {
        return new ProcessStartInfo {
            FileName = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "DropMesh.Host.exe"),
            Arguments = arguments, UseShellExecute = false, CreateNoWindow = true, RedirectStandardInput = true,
            RedirectStandardOutput = true, RedirectStandardError = true, StandardOutputEncoding = Encoding.UTF8
        };
    }

    static bool Local(string value, out IPAddress ip)
    {
        return IPAddress.TryParse(value, out ip) && (Private(ip) || ip.Equals(IPAddress.Loopback));
    }

    async void Search()
    {
        IPAddress ip;
        if (!Local(Get<ComboBox>("Address").Text.Trim(), out ip)) {
            Text("Status", "Choose a local IPv4 address to search.");
            return;
        }
        var box = Get<ComboBox>("Endpoint");
        var search = Get<Button>("Search");
        search.IsEnabled = Get<Button>("Start").IsEnabled = false;
        Text("Status", "Looking for nearby hosts…");
        try {
            using (var process = Process.Start(Companion("--nearby " + ip))) {
                var errors = process.StandardError.ReadToEndAsync();
                string results = await process.StandardOutput.ReadToEndAsync();
                if ((await errors).Length != 0) throw new IOException();
                string typed = box.Text;
                box.Items.Clear();
                foreach (var item in results.Split(new[] {'\r', '\n'}, StringSplitOptions.RemoveEmptyEntries))
                    box.Items.Add(item);
                box.Text = typed;
                if (box.Items.Count > 0 && Joining && Window.IsVisible) box.IsDropDownOpen = true;
                Text("Status", box.Items.Count > 0 ? "Choose a host and check its address." : "No nearby hosts found. Enter the address and port manually.");
            }
        } catch (Exception) {
            Text("Status", "Search unavailable. Enter the host address and port manually.");
        } finally {
            search.IsEnabled = Get<Button>("Start").IsEnabled = true;
        }
    }

    async void Start()
    {
        if (host != null) return;
        IPAddress ip = null;
        if (!Joining && !Local(Get<ComboBox>("Address").Text.Trim(), out ip)) {
            Text("Status", "Select a private IPv4 address. Use 127.0.0.1 only for a test on this PC.");
            return;
        }
        if ((!Joining || Sending) && !File.Exists(source)) { Text("Status", "Choose a file to share first."); return; }
        string error = null;
        try {
            string arguments, invitation = null;
            if (!Sending) {
                destination = LocalPath(Field("Destination"));
                if (Directory.Exists(destination) || (File.Exists(destination) && !File.Exists(destination + ".dropmesh.sqlite3")))
                    throw new IOException("That destination already exists. Choose a new name for the incoming file.");
                if (Path.GetDirectoryName(destination) == inbox) Directory.CreateDirectory(inbox);
                if (!Directory.Exists(Path.GetDirectoryName(destination)))
                    throw new IOException("Choose an existing local folder for the incoming file.");
            }
            if ((!Joining || Sending) && Field("KeyFile") != "" && String.Equals(LocalPath(source), LocalPath(Field("KeyFile")), StringComparison.OrdinalIgnoreCase))
                throw new IOException("Choose a different file. Your private key must stay on this PC.");
            if (Joining) {
                var endpoint = Get<ComboBox>("Endpoint").Text.Trim().Split(':');
                ushort port;
                if (endpoint.Length != 2 || !Local(endpoint[0], out ip) || !ushort.TryParse(endpoint[1], out port) || port == 0 || port == 443)
                    throw new IOException("Enter a private IPv4 address and port, such as 192.168.1.20:8443.");
                invitation = Get<PasswordBox>("InvitationKey").Password;
                if (invitation.Length != 32 || !invitation.All(Uri.IsHexDigit))
                    throw new IOException("Enter the 32 characters shown on the host.");
                arguments = "--join " + ip + ":" + port + (Sending ? " send " : " receive ") + "\"" + (Sending ? source : destination) + "\"";
            } else {
                if (Field("Certificate") == "" || Field("KeyFile") == "")
                    throw new IOException("Choose the HTTPS certificate and its private key.");
                string cert = LocalPath(Field("Certificate")), key = LocalPath(Field("KeyFile"));
                if (!File.Exists(cert) || !File.Exists(key))
                    throw new IOException("Check the certificate and private key paths.");
                arguments = "--desktop " + ip + ":0 " + String.Join(" ", new[] {cert, key, source, destination}.Select(p => "\"" + p + "\""));
            }
            endReason = saved = null;
            stopping = pairing = false;
            Show("Location", false);
            Show("Setup", false); Show("Start", false); Show("Session", true); Show("Stop", true);
            State("Preparing", "#B67722");
            Text("Summary", Joining ? (Sending ? "Sending " + source : "Receiving as " + destination)
                : "Sharing " + Path.GetFileName(source) + "   ·   Receiving as " + destination);
            Activity("Preparing your session", Joining ? "Contacting the host…" : "Preparing a private copy…", "You can stop at any time.");
            Text("Status", Joining ? "Check the fingerprint on the host before approving." : "Checking the certificate and opening the local address.");
            host = Process.Start(Companion(arguments));
            if (Joining) {
                Get<PasswordBox>("InvitationKey").Clear();
                host.StandardInput.WriteLine(invitation);
            }
            var errors = host.StandardError.ReadToEndAsync();
            string line;
            while ((line = await host.StandardOutput.ReadLineAsync()) != null)
                if (!stopping) Event(line);
            string reason = await errors;
            if (!stopping && reason.Length > 0)
                error = Joining ? endReason ?? "Could not join or transfer. Check the invitation, host approval, file and destination." : "Could not start or continue sharing. Check the address, PEM files, destination and free space.";
        } catch (Exception e) {
            error = host == null && e is IOException ? e.Message : "Cannot run the host. Check the app folder and selected files.";
        } finally {
            if (host != null) {
                if (!stopping) host.StandardInput.Close();
                host.Dispose();
                host = null;
            }
            HideInvite();
            Show("Decision", false); Show("Stop", false); Show("Session", false);
            Show("Setup", true); Show("Start", true);
            State("Idle", "#82989F");
            Text("Status", error ?? endReason ?? (saved != null ? "Session ended. The received file was saved and verified." : "Session ended. Start again for a new invitation."));
        }
    }

    void HideInvite()
    {
        timer.Stop();
        Show("Invitation", false);
        Text("Fingerprint", "");
        Get<TextBox>("Origin").Clear();
        Get<TextBox>("Invite").Clear();
        Get<Image>("QR").Source = null;
    }

    void Activity(string title, string detail, string hint)
    {
        HideInvite();
        Show("Activity", true);
        Show("Code", false); Show("Decision", false); Show("Progress", false);
        Text("Code", "");
        Text("Heading", title); Text("Detail", detail); Text("Hint", hint);
    }

    void Stop()
    {
        if (host == null || stopping) return;
        stopping = true;
        Activity("Ending session", "Stopping sharing…", "");
        host.StandardInput.Close();
    }

    void Countdown()
    {
        int seconds = 120 - (int)elapsed.Elapsed.TotalSeconds;
        if (seconds <= 0) {
            endReason = "Invitation expired. Start a new session.";
            Stop();
        } else {
            Text("TimeLeft", String.Format("Invitation expires in {0}:{1:00}", seconds / 60, seconds % 60));
        }
    }

    void Answer(bool allow)
    {
        if (host == null || stopping || Get<StackPanel>("Decision").Visibility != Visibility.Visible) return;
        Activity("Connected", allow ? "Checking the request…" : "Request declined", "");
        try { host.StandardInput.WriteLine(allow ? "yes" : "no"); }
        catch (IOException) { Stop(); return; }
        if (Joining && !allow) endReason = "Request declined.";
        if (!pairing) State("Connected", "#006B60");
        if (pairing && !allow) { endReason = "Connection declined. Start again for a new invitation."; Stop(); }
        else if (pairing) Text("Heading", "Connecting");
        else Text("Status", allow ? "Checking the request…" : "Request declined.");
    }

    static BitmapSource Matrix(string bits)
    {
        int side = (int)Math.Sqrt(bits.Length);
        int width = side + 8;
        byte[] pixels = Enumerable.Repeat((byte)255, width * width).ToArray();
        for (int i = 0; i < bits.Length; i++)
            if (bits[i] == '1') pixels[(i / side + 4) * width + i % side + 4] = 0;
        return BitmapSource.Create(width, width, 96, 96, PixelFormats.Gray8, null, pixels, width);
    }

    void Event(string line)
    {
        var parts = line.Split(new[] {' '}, 2);
        string data = parts.Length == 2 ? parts[1] : "";
        switch (parts[0]) {
            case "ready":
                var url = new Uri(data);
                Get<TextBox>("Origin").Text = url.GetLeftPart(UriPartial.Authority);
                Get<TextBox>("Invite").Text = url.Fragment.Substring(1);
                State("Waiting", "#B67722");
                Text("Heading", "Connect a device");
                Show("Activity", false); Show("Invitation", true);
                Text("Status", url.IsLoopback ? "Local test only. Open this address on this PC."
                    : "Use a trusted certificate. Stop if the browser shows a security warning.");
                elapsed.Restart(); timer.Start(); Countdown();
                break;
            case "fingerprint":
                Text("Fingerprint", "Host fingerprint\n" + data);
                break;
            case "qr":
                Get<Image>("QR").Source = Matrix(data);
                break;
            case "pairing":
                Activity("Confirm on the host", "Do the codes match?", "Approve on the host only if these six digits match.");
                Text("Code", data); Show("Code", true);
                State("Pairing", "#B67722");
                Text("Status", "Waiting for host approval.");
                break;
            case "complete":
                endReason = Sending ? "The host confirmed the verified save." : "Received and verified the file.";
                break;
            case "approve":
                if (data.StartsWith("Match host fingerprint ", StringComparison.Ordinal)) {
                    Activity("Check the host fingerprint", data.Substring("Match host fingerprint ".Length),
                        "Compare every group on both screens. Decline if any group differs.");
                    State("Check identity", "#B67722");
                    Show("Decision", true);
                    Get<Button>("Decline").Focus();
                    break;
                }
                pairing = data.StartsWith("Pair browser showing ", StringComparison.Ordinal);
                Activity(pairing ? "Confirm connection" : "Incoming request",
                    pairing ? "Do the codes match?" : data,
                    pairing ? "Compare these six digits with the other device before approving." :
                    "Paired device   ·   " + destination);
                if (pairing) {
                    Text("Code", data.Substring("Pair browser showing ".Length, 6));
                    Show("Code", true);
                    timer.Start();
                }
                State("Approval needed", "#B67722");
                Text("Status", "Only approve a request you recognize.");
                Show("Decision", true);
                Get<Button>("Decline").Focus();
                break;
            case "paired":
                pairing = false;
                Activity("Device connected", "Ready to transfer", Joining ? "Waiting for the file offer and approval." : "The paired device can download your file or offer one in return.");
                State("Connected", "#006B60");
                Text("Status", "No other device can join this session.");
                break;
            case "progress":
                var counts = data.Split(' ');
                long bytes = long.Parse(counts[0]), size = long.Parse(counts[1]);
                Activity(Sending ? "Sending file" : "Receiving file", Path.GetFileName(Sending ? source : destination),
                    String.Format("{0:N0} of {1:N0} bytes verified", bytes, size));
                Get<ProgressBar>("Progress").Value = size == 0 ? 0 : 100.0 * bytes / size;
                Show("Progress", true);
                State(Sending ? "Sending" : "Receiving", "#006B60");
                Text("Status", "To resume after stopping, pair again with the same file and destination.");
                break;
            case "failed":
                Activity("Device connected", "Transfer could not continue", "Check the file, destination, and free space. Retry from the paired browser.");
                State("Connected", "#006B60");
                Text("Status", "Existing files are preserved.");
                break;
            case "cancelled":
                Activity("Device connected", "Upload cancelled", "The partial file was removed.");
                State("Connected", "#006B60");
                Text("Status", "The browser can offer another file.");
                break;
            case "confirmed":
            case "saved":
                saved = destination;
                Activity("Transfer complete", "Saved and verified", saved);
                State("Connected", "#006B60");
                Text("Status", "Start a new session to receive another file.");
                Show("Location", true);
                break;
        }
    }
}
