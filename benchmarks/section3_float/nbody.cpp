#include <iostream>
#include <vector>
#include <cmath>

struct Body {
    double x, y, z;
    double vx, vy, vz;
    double mass;
};

static double run_nbody(int steps) {
    Body b[5] = {
        // Sun
        { 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 39.47841760435743 },
        // Jupiter
        { 4.84143144246472090, -1.16032004402742839, -0.103622044471123109,
          0.00166007664274403694 * 365.24, 0.00769901118481405016 * 365.24, -0.0000690460016972063 * 365.24,
          0.000954791938424326609 * 39.47841760435743 },
        // Saturn
        { 8.34336641819975698, 4.12479856412430479, -0.403523417114321381,
          -0.00276742510726862411 * 365.24, 0.00499852801234917238 * 365.24, 0.00002304172975737639 * 365.24,
          0.000285885980666130812 * 39.47841760435743 },
        // Uranus
        { 12.8943695621391310, -15.1111514016986312, -0.223307578892655734,
          0.00296460137564761618 * 365.24, 0.00237847173974827284 * 365.24, -0.0000296589568540237556 * 365.24,
          0.0000436624404335156298 * 39.47841760435743 },
        // Neptune
        { 15.3796971148509165, -25.9193146099879641, 0.179258772950371181,
          0.00268067772490389322 * 365.24, 0.00162824170038242295 * 365.24, -0.0000951592254519715870 * 365.24,
          0.0000515138902046611451 * 39.47841760435743 }
    };

    double dt = 0.01;
    for (int step = 0; step < steps; step++) {
        for (int i = 0; i < 5; i++) {
            for (int j = i + 1; j < 5; j++) {
                double dx = b[i].x - b[j].x;
                double dy = b[i].y - b[j].y;
                double dz = b[i].z - b[j].z;
                double dist2 = dx * dx + dy * dy + dz * dz;
                double dist = std::sqrt(dist2);
                double mag = dt / (dist * dist2);

                b[i].vx -= dx * b[j].mass * mag;
                b[i].vy -= dy * b[j].mass * mag;
                b[i].vz -= dz * b[j].mass * mag;

                b[j].vx += dx * b[i].mass * mag;
                b[j].vy += dy * b[i].mass * mag;
                b[j].vz += dz * b[i].mass * mag;
            }
        }
        for (int k = 0; k < 5; k++) {
            b[k].x += dt * b[k].vx;
            b[k].y += dt * b[k].vy;
            b[k].z += dt * b[k].vz;
        }
    }
    return b[0].x + b[1].x;
}

int main() {
    int steps = 250000;
    double res = run_nbody(steps);
    std::cout << "N-Body Complete: val=" << (long long)(res * 1000.0) << "\n";
    return 0;
}
