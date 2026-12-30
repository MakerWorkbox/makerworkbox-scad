// A single open bin on the occupied Gridfinity pads. Dimensions in mm.
$fn = 32;
module footprint() {
    union() for (p = pads) translate(p) square(pitch, center=true);
}
module profile(inset) {
    offset(r=4-inset) offset(delta=-4) footprint();
}
module pad_slice(z, inset) {
    translate([0,0,z]) linear_extrude(height=0.01)
        offset(r=4-inset) square(pitch-8, center=true);
}
module pad() {
    hull() {
        pad_slice(0, 3.2);
        pad_slice(0.8, 2.4);
    }
    hull() {
        pad_slice(0.8, 2.4);
        pad_slice(2.6, 2.4);
    }
    hull() {
        pad_slice(2.6, 2.4);
        pad_slice(4.75, 0.25);
    }
}
// Build the floor across the seams, then cut one continuous cavity.
// Small horizontal layers follow the stacking ledge around concave corners.
wall = top < 42 ? 0.95 : top < 84 ? 1.2 : 1.6;
module cavity(z, h, inset) {
    translate([0,0,z]) linear_extrude(height=h+0.02) profile(inset);
}
union() {
    for (p=pads) translate(p) pad();
    difference() {
        translate([0,0,4.75]) linear_extrude(height=top+3.74-4.75) profile(0.25);
        union() {
            if (top>8) {
                cavity(5.95,top-8.95,0.25+wall);
                for (i=[0:8]) cavity(top-3+i*0.2,0.2,0.25+wall+(2.6-wall)*i/9);
            }
            cavity(max(5.95,top-1.2),min(1.2,top-5.95),2.85);
            for (i=[0:3]) cavity(top+i*0.175,0.175,2.85-(i+1)*0.175);
            cavity(top+0.7,1.8,2.15);
            for (i=[0:6]) cavity(top+2.5+i*0.2,0.2,1.95-i*0.2);
        }
    }
}
