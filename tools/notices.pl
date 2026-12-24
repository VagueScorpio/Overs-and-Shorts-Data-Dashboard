# Writes THIRD-PARTY-NOTICES.txt: the libraries inside the exe, and their
# licenses. Run it from the project folder after changing a library:
#   perl tools/notices.pl
use strict;
use warnings;

my %crates;
my $tree = 'cargo tree --locked -p over-short-dashboard -e normal --target x86_64-pc-windows-msvc --prefix none';
for (`$tree -f "{p}|{l}"`) {
    chomp;
    s/ \(\*\)$//;
    my ($crate, $license) = split /\|/;
    my ($name, $version) = $crate =~ /^(\S+) v(\S+)/ or next;
    next if $crate =~ / \(.*[\\\/:]/ && $crate !~ /proc-macro/;    # our own crates
    $crates{"$name $version"} = $license;
}
die "cargo tree gave nothing\n" unless %crates;

my $home = $ENV{CARGO_HOME} || "$ENV{USERPROFILE}/.cargo";
$home =~ s/\\/\//g;
my ($registry) = grep { -d } map { "$home/registry/src/$_" } do { opendir my $d, "$home/registry/src" or die; grep { !/^\./ } readdir $d };

# OpenSSL and SQLCipher come inside other crates and are not Rust crates themselves.
my %extra;
for (`cargo tree --locked -p over-short-dashboard -e normal,build --target x86_64-pc-windows-msvc --prefix none -f "{p}"`) {
    $extra{$1} = "$1-$2" if /^(openssl-src|libsqlite3-sys|sqlcipher-src) v(\S+)/;
}

# Where a library offers a choice, MIT is the one used, so its text is enough.
sub texts {
    my @all = files(@_);
    @all = grep { $_->[0] !~ /apache/i } @all if grep { $_->[0] =~ /mit/i } @all;
    return map { $_->[1] } @all;
}

sub files {
    my ($dir) = @_;
    my @found;
    opendir my $d, $dir or return;
    for my $f (sort readdir $d) {
        next if $f =~ /^\./;
        push @found, files("$dir/$f") if -d "$dir/$f" && $f =~ /^(licenses?|fonts|openssl|sqlcipher)$/i;
        next unless -f "$dir/$f" && $f =~ /^(licen[sc]e|copying|copyright|notice|unlicense|ofl|ufl)|licen[sc]e\.(txt|md)$/i || $dir =~ /fonts$/ && $f =~ /\.txt$/;
        open my $h, '<:raw', "$dir/$f" or next;
        local $/;
        my $t = <$h>;
        $t =~ s/\r//g;
        $t =~ s/[ \t]+$//mg;
        $t =~ s/^\s*\n|\s+$//g;
        push @found, [$f, $t] if length $t && $t !~ /GNU GENERAL PUBLIC LICENSE/;
    }
    return @found;
}

my (%users, @order, @none, %same);

sub add {
    my ($t, $who) = @_;
    (my $key = lc $t) =~ s{\W+}{}g;
    my $first = $same{$key} //= $t;
    push @order, $first unless $users{$first};
    push @{ $users{$first} }, $who;
}

for my $c (sort keys %crates) {
    (my $dir = "$registry/$c") =~ s/ ([^ ]+)$/-$1/;
    my @t = texts($dir);
    push @none, "$c ($crates{$c})" unless @t;
    add($_, $c) for @t;
}
for my $c (sort keys %extra) {
    add($_, "$c, with the code it brings") for texts("$registry/$extra{$c}");
}

open my $out, '>:raw', 'THIRD-PARTY-NOTICES.txt' or die;
print $out "THIRD-PARTY NOTICES\n\nThe app is under the MIT license in the file LICENSE. Its exe also holds the\nopen-source libraries below. Thank you to the people who wrote them.\n\n";
print $out "SQLite is in the public domain. SQLCipher is Copyright (c) Zetetic LLC, and\nOpenSSL is Copyright (c) The OpenSSL Project Authors. Their licenses are below.\n\nLIBRARIES\n\n";
printf $out "  %-40s %s\n", $_, $crates{$_} || 'see below' for sort keys %crates;
if (@none) {
    print $out "\nThese came without a license file. Each is offered under the license named\nabove, and its text is the same as the one printed below for others.\n\n";
    print $out "  $_\n" for @none;
}
print $out "\nLICENSES\n";
for my $t (@order) {
    my %seen;
    print $out "\n", '=' x 72, "\nFor: ", join(', ', grep { !$seen{$_}++ } @{ $users{$t} }), "\n", '=' x 72, "\n\n$t\n";
}
print scalar(keys %crates), " libraries, ", scalar(@order), " license texts, ", scalar(@none), " without a file\n";
