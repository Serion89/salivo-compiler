using System;
using System.Security.Cryptography;
using System.Text;

class Program {
    static int RunShaBench(int iters) {
        using SHA256 sha256 = SHA256.Create();
        int checksum = 0;
        for (int i = 0; i < iters; i++) {
            string msg = $"transaction_id_{i}_amount_9999_status_verified";
            byte[] bytes = Encoding.UTF8.GetBytes(msg);
            byte[] hash = sha256.ComputeHash(bytes);
            string hex = Convert.ToHexString(hash).ToLowerInvariant();
            checksum += hex[0] + hex[63];
        }
        return checksum;
    }

    static void Main() {
        int iters = 25000;
        int res = RunShaBench(iters);
        Console.WriteLine($"SHA256 Complete: checksum={res}");
    }
}
