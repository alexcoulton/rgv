# Checking RGV's "IGV comparison" rows against IGV

`IgvRows.java` runs IGV's own row packer (`AlignmentPacker.packDense`, from an installed IGV)
on the reads IGV would load for a view, with IGV's default filters and downsampling off, and
prints each read's row. `compare_rows.py` compares that table with RGV's.

```sh
LIB=/Applications/IGV_2.19.8.app/Contents/Java/lib
javac -nowarn -cp "$LIB/*" IgvRows.java

# IGV's rows for the view chr1:5000-6000 (arguments are 0-based, half-open).
java -cp "$LIB/*:." IgvRows reads.bam chr1 4999 6000 > igv_rows.tsv

# RGV's rows: apply the "IGV comparison" preset, jump to the same view, then send the
# control-service option `write_read_rows` with a file path.
python3 compare_rows.py rgv_rows.tsv igv_rows.tsv
```

IGV keeps what it loaded until the view leaves it, and RGV's mode follows the same rule, so
compare after a jump to somewhere new: a view inside the previous load keeps the previous rows
in both programs, while the harness always packs as if freshly loaded.
