using System;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;

internal static class DesktopTest
{
    static Desktop ui;
    static string origin, folder;
    static readonly CookieContainer cookies = new CookieContainer();

    [STAThread]
    static int Main()
    {
        var app = new Application();
        app.Startup += async delegate {
            try {
                ui = new Desktop();
                await Run();
                app.Shutdown(0);
            } catch (Exception error) {
                Console.Error.WriteLine(error);
                app.Shutdown(1);
            }
        };
        return app.Run();
    }

    static void Check(bool ok, string reason)
    {
        if (!ok) throw new Exception(reason);
    }

    static void Click(string name)
    {
        var button = ui.Get<Button>(name);
        Check(button.Visibility == Visibility.Visible && button.IsEnabled, name + " unavailable");
        button.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
    }

    static async Task Wait(Func<bool> condition)
    {
        for (int i = 0; i < 300 && !condition(); i++) await Task.Delay(50);
        Check(condition(), "Timed out. " + ui.Get<TextBlock>("Status").Text);
    }

    static void Render(string name, int width, int height)
    {
        var root = (FrameworkElement)ui.Window.Content;
        root.Measure(new Size(width, height));
        root.Arrange(new Rect(0, 0, width, height));
        root.UpdateLayout();
        var bitmap = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
        bitmap.Render(root);
        var encoder = new PngBitmapEncoder();
        encoder.Frames.Add(BitmapFrame.Create(bitmap));
        using (var file = File.Create(Path.Combine("target", name + ".png"))) encoder.Save(file);
    }

    static async Task<HttpWebResponse> Request(string path, string method, byte[] data, string id = null, string hash = null)
    {
        var req = (HttpWebRequest)WebRequest.Create(origin + path);
        req.CookieContainer = cookies;
        req.Proxy = null;
        req.Method = method;
        req.Headers["Origin"] = origin;
        req.ContentType = "application/json";
        if (id != null) {
            req.Headers["X-Transfer-Id"] = id;
            req.Headers["X-BLAKE3"] = hash;
        }
        if (data != null) {
            req.ContentLength = data.Length;
            using (var stream = await req.GetRequestStreamAsync())
                await stream.WriteAsync(data, 0, data.Length);
        }
        try { return (HttpWebResponse)await req.GetResponseAsync(); }
        catch (WebException error) { if (error.Response == null) throw; return (HttpWebResponse)error.Response; }
    }

    static async Task<string> Read(Task<HttpWebResponse> task, int status)
    {
        using (var response = await task) {
            Check((int)response.StatusCode == status, "Unexpected status " + response.StatusCode);
            using (var reader = new StreamReader(response.GetResponseStream())) return await reader.ReadToEndAsync();
        }
    }

    static async Task Run()
    {
        Render("desktop", 888, 650);
        Render("desktop-small", 700, 472);
        Click("Start");
        Check(ui.Get<TextBlock>("Status").Text.Contains("Choose a file"), "Missing file validation");
        folder = Path.Combine(Path.GetTempPath(), "DropMesh test " + Guid.NewGuid());
        Directory.CreateDirectory(folder);
        string key = Path.Combine(folder, "test.key"), cert = Path.Combine(folder, "test.pem");
        string source = Path.Combine(folder, "résumé.txt"), output = Path.Combine(folder, "result.txt");
        Exception failure = null;
        try {
            var info = new ProcessStartInfo("openssl",
                "req -x509 -newkey rsa:2048 -nodes -keyout test.key -out test.pem -days 1 -subj /CN=localhost -addext subjectAltName=IP:127.0.0.1") {
                WorkingDirectory = folder, UseShellExecute = false, CreateNoWindow = true, RedirectStandardError = true
            };
            using (var process = Process.Start(info)) {
                process.StandardError.ReadToEnd();
                process.WaitForExit();
                Check(process.ExitCode == 0, "Certificate generation failed");
            }
            string pin = new X509Certificate2(cert).Thumbprint;
            ServicePointManager.ServerCertificateValidationCallback = (s, c, chain, e) => c.GetCertHashString() == pin;
            ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
            File.WriteAllText(source, "transfer fixture");
            ui.SelectFile(source);
            ui.Get<ComboBox>("Address").Text = "127.0.0.1";
            ui.Get<TextBox>("Destination").Text = output;
            ui.Get<TextBox>("Certificate").Text = cert;
            ui.Get<TextBox>("KeyFile").Text = key;
            File.WriteAllText(output, "existing");
            Click("Start");
            Check(File.ReadAllText(output) == "existing" && ui.Get<TextBlock>("Status").Text.Contains("already exists"), "Existing file protection");
            File.Delete(output);
            Click("Start");
            await Wait(() => ui.Get<Image>("QR").Source != null);
            origin = ui.Get<TextBox>("Origin").Text;
            string invite = ui.Get<TextBox>("Invite").Text;
            Check(invite.Length == 32, "Missing invitation");
            Render("desktop-invite", 888, 650);
            var pair = Request("/join", "POST", Encoding.UTF8.GetBytes(invite + ":152403"));
            await Wait(() => ui.Get<TextBlock>("Code").Text == "152403");
            Check(ui.Get<Image>("QR").Source == null, "Invitation visible after pairing");
            Render("desktop-approval", 700, 472);
            Click("Approve");
            await Read(pair, 200);
            string manifest = await Read(Request("/api/offer", "GET", null), 200);
            Check(await Read(Request("/api/download", "GET", null), 200) == File.ReadAllText(source), "Download mismatch");
            foreach (string action in new[] {"Decline", "Approve"}) {
                var offer = Request("/api/offer", "POST", Encoding.UTF8.GetBytes(manifest));
                await Wait(() => ui.Get<StackPanel>("Decision").Visibility == Visibility.Visible);
                Check(ui.Get<TextBlock>("Detail").Text.Contains("résumé.txt"), "Incorrect approval name");
                Click(action);
                string plan = await Read(offer, action == "Decline" ? 403 : 202);
                if (action == "Decline") { Check(!File.Exists(output), "Decline wrote output"); continue; }
                string id = Regex.Match(plan, "\"id\":\"([0-9a-f]+)\"").Groups[1].Value;
                string digest = Regex.Match(manifest, "\"digest\":\"([0-9a-f]+)\"").Groups[1].Value;
                await Read(Request("/api/chunk/0", "PUT", File.ReadAllBytes(source), id, digest), 201);
            }
            await Wait(() => ui.Get<Button>("Location").Visibility == Visibility.Visible);
            Check(File.ReadAllText(output) == File.ReadAllText(source), "Saved copy mismatch");
            Click("Stop");
            await Wait(() => ui.Get<Button>("Start").Visibility == Visibility.Visible);
            Click("Start");
            await Wait(() => ui.Get<Image>("QR").Source != null);
            Check(invite != ui.Get<TextBox>("Invite").Text, "Invitation reused");
            origin = ui.Get<TextBox>("Origin").Text;
            var pending = Request("/join", "POST", Encoding.UTF8.GetBytes(ui.Get<TextBox>("Invite").Text + ":202020"));
            await Wait(() => ui.Get<TextBlock>("Code").Text == "202020");
            Click("Stop");
            await Wait(() => ui.Get<Button>("Start").Visibility == Visibility.Visible);
            try { using (var response = await pending) Check(response.StatusCode != HttpStatusCode.OK, "Pending pairing approved"); }
            catch (WebException) { }
            var server = ui;
            foreach (bool sending in new[] {false,true}) {
                ui = server;
                var target = Path.Combine(folder, sending ? "sent.bin" : "download.bin");
                ui.Get<TextBox>("Destination").Text = sending ? target : output;
                Click("Start");
                await Wait(() => ui.Get<TextBlock>("Fingerprint").Text.Length > 0 && ui.Get<Image>("QR").Source != null);
                string keyText = ui.Get<TextBox>("Invite").Text;
                string endpoint = new Uri(ui.Get<TextBox>("Origin").Text).Authority;
                string fingerprint = ui.Get<TextBlock>("Fingerprint").Text.Split('\n')[1];
                ui = new Desktop();
                var client = ui;
                ui.Get<RadioButton>(sending ? "SendMode" : "ReceiveMode").IsChecked = true;
                ui.Get<ComboBox>("Address").Text = "127.0.0.1";
                if (sending) ui.SelectFile(source);
                else ui.Get<TextBox>("Destination").Text = target;
                if (!sending) {
                    Click("Search");
                    await Wait(() => ui.Get<Button>("Search").IsEnabled);
                    Check(ui.Get<ComboBox>("Endpoint").Items.Contains(endpoint), "Discovery did not list host");
                }
                ui.Get<ComboBox>("Endpoint").Text = endpoint;
                ui.Get<PasswordBox>("InvitationKey").Password = keyText;
                Render("desktop-" + (sending ? "send" : "receive"), 888, 650);
                Click("Start");
                await Wait(() => ui.Get<StackPanel>("Decision").Visibility == Visibility.Visible);
                Check(ui.Get<TextBlock>("Detail").Text == fingerprint, "Wrong fingerprint");
                Click("Approve");
                await Wait(() => server.Get<TextBlock>("Code").Text.Length == 6 && client.Get<TextBlock>("Code").Text.Length == 6);
                ui = server;
                Check(ui.Get<TextBlock>("Code").Text == client.Get<TextBlock>("Code").Text, "Pairing codes differ");
                Click("Approve");
                ui = sending ? server : client;
                await Wait(() => ui.Get<StackPanel>("Decision").Visibility == Visibility.Visible);
                Check(ui.Get<TextBlock>("Detail").Text.Contains("résumé.txt"), "Wrong offer");
                Click("Approve");
                await Wait(() => client.Get<Button>("Start").Visibility == Visibility.Visible && server.Get<Button>("Start").Visibility == Visibility.Visible);
                Check(File.ReadAllText(target) == File.ReadAllText(source), "Native transfer mismatch");
                Check(client.Get<TextBlock>("Status").Text.Contains("verified"), "Missing confirmation");
            }
            Console.WriteLine("Native discovery, manual entry, pairing, send and receive passed.");
            Console.WriteLine("Desktop controls, pairing, download, rejection, verified save, restart and pending stop passed.");
        } catch (Exception e) { failure = e; }
        if (ui.Get<Button>("Stop").Visibility == Visibility.Visible) {
            Click("Stop");
            await Wait(() => ui.Get<Button>("Start").Visibility == Visibility.Visible);
        }
        Directory.Delete(folder, true);
        if (failure != null) System.Runtime.ExceptionServices.ExceptionDispatchInfo.Capture(failure).Throw();
    }
}
